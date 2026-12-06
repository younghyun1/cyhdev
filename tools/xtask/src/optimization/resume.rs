//! Continues a failed campaign from the compiled stages it finished, so a
//! failure late in the sequence does not repeat hours of release builds.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use serde::Deserialize;
use serde_json::json;

use super::{
    artifacts,
    config::Config,
    container, coverage, files, inventory, process,
    state::{CompiledStage, ReceiptStatus, Stage, State},
};
use crate::{TaskError, TaskResult};

/// The fields of an earlier receipt that a resumption relies on.
#[derive(Debug, Deserialize)]
pub(super) struct Earlier {
    pub schema_version: u8,
    pub status: ReceiptStatus,
    #[serde(default)]
    pub kind: Option<String>,
    pub stages: Vec<Recorded>,
    pub revision: String,
    pub campaign_sha256: String,
    pub target_cpu: String,
    pub source_date_epoch: String,
    pub builder_image: String,
    pub toolchain_sha256: String,
    pub packages_sha256: String,
}

/// A stage entry in an earlier receipt.
#[derive(Debug, Deserialize)]
pub(super) struct Recorded {
    pub stage: String,
    pub binary_sha256: String,
}

/// A checked earlier run and the compiled stages a resumed run copies from it.
pub(super) struct Resumption {
    pub directory: PathBuf,
    pub earlier: Earlier,
    pub completed: Vec<CompiledStage>,
}

/// Checks that `previous` can be continued by this checkout and config, and
/// finds the compiled stages it finished.
pub(super) fn plan(
    root: &Path,
    previous: &Path,
    config: &Config,
    revision: &str,
) -> TaskResult<Resumption> {
    let directory = previous.canonicalize().map_err(|error| {
        TaskError(format!(
            "cannot resolve the earlier run {}: {error}",
            previous.display()
        ))
    })?;
    let earlier: Earlier = files::read_json(&directory.join("receipt.json"), 4 * 1024 * 1024)
        .map_err(|error| {
            TaskError(format!(
                "{} cannot be resumed: {error}",
                directory.display()
            ))
        })?;
    eligible(&earlier, &config.target_cpu)?;
    let output = process::output(
        Command::new("git")
            .args(["diff", "--name-only", "--no-renames", "-z"])
            .args([earlier.revision.as_str(), revision, "--"])
            .current_dir(root),
    )?;
    if let Some(path) = output
        .split('\0')
        .find(|path| !path.is_empty() && !orchestration(path))
    {
        return Err(TaskError(format!(
            "{path} changed since {}; its stages would mix with builds of other sources, so start a fresh campaign",
            earlier.revision
        )));
    }
    // Every compile of a resumed run uses the earlier image: it holds that
    // run's source, toolchain and packages, so the stages stay comparable.
    container::existing(&earlier.builder_image).map_err(|error| {
        TaskError(format!(
            "the earlier builder image is unavailable, so start a fresh campaign: {error}"
        ))
    })?;
    for (name, digest) in [
        ("toolchain.txt", &earlier.toolchain_sha256),
        ("packages.txt", &earlier.packages_sha256),
    ] {
        if files::digest(&directory.join(name))? != *digest {
            return Err(TaskError(format!(
                "{name} in the earlier run no longer matches its receipt"
            )));
        }
    }
    let policy = root.join("tools/optimization/coverage.json");
    let completed = completed(&earlier.stages, &|stage, digest| {
        trained(&directory, &policy, stage, digest, &earlier.campaign_sha256)
    });
    if completed.is_empty() {
        return Err(TaskError(format!(
            "{} finished no compiled stage; start a fresh campaign",
            directory.display()
        )));
    }
    Ok(Resumption {
        directory,
        earlier,
        completed,
    })
}

/// Refuses receipts a resumption cannot continue: other schemas, runs that
/// did not fail, re-benchmarks, and runs tuned for another CPU.
pub(super) fn eligible(earlier: &Earlier, target_cpu: &str) -> TaskResult<()> {
    if earlier.schema_version != 1 {
        return Err(TaskError(format!(
            "unsupported receipt schema {}",
            earlier.schema_version
        )));
    }
    if earlier.kind.is_some() || earlier.status != ReceiptStatus::Failed {
        return Err(TaskError(format!(
            "only a failed campaign can be resumed; this run is {} with status {:?}",
            earlier.kind.as_deref().unwrap_or("a campaign"),
            earlier.status
        )));
    }
    if earlier.revision.len() != 40
        || !earlier
            .revision
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(TaskError(
            "the earlier receipt has no commit identity".into(),
        ));
    }
    if earlier.target_cpu != target_cpu {
        return Err(TaskError(format!(
            "the earlier run targets {}, this campaign {target_cpu}",
            earlier.target_cpu
        )));
    }
    Ok(())
}

/// Whether a changed path leaves an earlier run's stages comparable with a
/// resumed one. Compiles reuse the earlier image, which holds the earlier
/// source, while training drivers, fixtures and the coverage policy run from
/// this checkout, so only the orchestrator and prose may differ.
pub(super) fn orchestration(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    path.starts_with("tools/xtask/")
        || path.starts_with("docs/")
        || matches!(name, "AGENTS.md" | "README.md")
        || (!path.contains('/') && path.ends_with(".md"))
}

/// The compiled stages, in build order, that the earlier run recorded and
/// whose training `trained` confirms for the recorded binary digest. The
/// first gap ends the sequence; the BOLT stages are always redone.
pub(super) fn completed(
    recorded: &[Recorded],
    trained: &dyn Fn(CompiledStage, &str) -> TaskResult<()>,
) -> Vec<CompiledStage> {
    let mut stages = Vec::new();
    for (stage, entry) in CompiledStage::ORDER.into_iter().zip(recorded) {
        if entry.stage != stage.stage().name() {
            break;
        }
        if let Err(error) = trained(stage, &entry.binary_sha256) {
            println!("Rebuilding from {}: {error}", stage.stage());
            break;
        }
        stages.push(stage);
    }
    stages
}

/// Files a compiled stage leaves in its run directory: backend, seed worker,
/// coverage report and ELF receipt.
pub(super) fn stage_files(stage: Stage) -> [String; 4] {
    [
        stage.binary().into(),
        stage.seed_binary().into(),
        format!("{stage}-coverage.json"),
        format!("{}-elf.json", stage.binary()),
    ]
}

/// Confirms what `State::train` confirmed when the earlier run trained this
/// stage: the recorded binary, complete coverage without failures against
/// that run's campaign, and for the instrumented stage its default profile.
fn trained(
    run: &Path,
    policy: &Path,
    stage: CompiledStage,
    digest: &str,
    campaign: &str,
) -> TaskResult<()> {
    let stage = stage.stage();
    if let Some(missing) = stage_files(stage)
        .into_iter()
        .find(|name| !run.join(name).is_file())
    {
        return Err(TaskError(format!("{missing} is missing")));
    }
    if files::digest(&run.join(stage.binary()))? != digest {
        return Err(TaskError(format!(
            "{} differs from its receipt",
            stage.binary()
        )));
    }
    coverage::check(
        &files::read_json(&run.join(format!("{stage}-coverage.json")), 8 * 1024 * 1024)?,
        &files::read_json(&run.join("surface.json"), 1024 * 1024)?,
        &files::read_json(policy, 1024 * 1024)?,
        stage.name(),
        digest,
        campaign,
    )?;
    if stage.collects_pgo_profile() && !artifacts::has_default_profile(run)? {
        return Err(TaskError(
            "its raw profiles lack the compiled-default profile".into(),
        ));
    }
    Ok(())
}

impl Resumption {
    /// Copies the completed stages, their raw profiles and the toolchain
    /// receipts into the fresh run, and takes over the earlier builder image.
    pub(super) fn adopt(&self, state: &mut State) -> TaskResult<()> {
        let run = state.directory.clone();
        for name in ["surface.json", "toolchain.txt", "packages.txt"] {
            files::copy(&self.directory.join(name), &run.join(name))?;
        }
        inventory::preflight(
            &state.root,
            &state.config.campaign,
            &run.join("surface.json"),
        )?;
        for stage in &self.completed {
            for name in stage_files(stage.stage()) {
                files::copy(&self.directory.join(&name), &run.join(&name))?;
            }
        }
        if self.completed.contains(&CompiledStage::Instrumented) {
            copy_profiles(&self.directory, &run)?;
        }
        state.image = self.earlier.builder_image.clone();
        state.receipt["resumed_from"] = json!(self.directory.display().to_string());
        state.receipt["source_revision"] = json!(self.earlier.revision);
        state.receipt["builder_image"] = json!(state.image);
        state.receipt["toolchain_sha256"] = json!(self.earlier.toolchain_sha256);
        state.receipt["packages_sha256"] = json!(self.earlier.packages_sha256);
        for (stage, recorded) in self.completed.iter().zip(&self.earlier.stages) {
            let stage = stage.stage();
            if files::digest(&run.join(stage.binary()))? != recorded.binary_sha256 {
                return Err(TaskError(format!(
                    "copied {} differs from its receipt",
                    stage.binary()
                )));
            }
            state.record(stage)?;
            println!("Resumed {stage} from {}", self.directory.display());
        }
        Ok(())
    }
}

/// Copies the earlier run's raw PGO profiles, which `artifacts::profiles`
/// checks are non-empty regular files with plain names.
fn copy_profiles(from: &Path, to: &Path) -> TaskResult<()> {
    for path in artifacts::profiles(from, "pgo")? {
        let name = path.rsplit('/').next().unwrap_or(path.as_str());
        files::copy(
            &from.join("raw/pgo").join(name),
            &to.join("raw/pgo").join(name),
        )?;
    }
    Ok(())
}
