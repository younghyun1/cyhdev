//! An isolated baseline, PGO, BOLT and acceptance sequence.

use std::{fs, path::Path};

use serde_json::json;

use crate::{TaskError, TaskResult};

use super::state::{CompiledStage, ReceiptStatus, Stage, State};
use super::{artifacts, config::Config, container, files, inventory, process, resume, rounds};

/// Inspect a campaign without compiling, execute it from a clean commit,
/// resume a failed run from the stages it compiled, or re-benchmark an
/// earlier run's binaries.
pub(crate) fn run(root: &Path, arguments: &[String]) -> TaskResult<()> {
    if arguments.len() == 2 && arguments[0] == "inventory" {
        return inventory::generate(root, &root.join(&arguments[1]));
    }
    if !matches!(
        (arguments.first().map(String::as_str), arguments.len()),
        (Some("plan" | "run"), 2) | (Some("plan" | "rebenchmark" | "resume"), 3)
    ) {
        return Err(TaskError(
            "usage: cargo xtask optimize inventory OUTPUT_DIR | plan CONFIG.json [RUN_DIR] | run CONFIG.json | <rebenchmark|resume> CONFIG.json RUN_DIR".into(),
        ));
    }
    let config_path = root.join(&arguments[1]);
    let config = Config::read(root, &config_path)?;
    if arguments[0] == "plan" {
        println!(
            "Campaign: {}; CPU: {}; runtime: {}\nStages: baseline build/coverage; PGO instrument/train/merge/build/coverage; BOLT instrument/train/merge/optimize/strip/coverage; {} rotated benchmark rounds of all three; compare; export\nRequires a clean commit, Linux x86-64 runner, Docker, complete live fixtures and benchmark reports. Output: target/optimization/{}/dist/",
            config.name,
            config.target_cpu,
            config.runtime_directory.display(),
            config.benchmark_rounds,
            config.name
        );
        // With a run directory, check a resumption without compiling anything.
        if let Some(previous) = arguments.get(2) {
            let resumption = resume::plan(
                root,
                &root.join(previous),
                &config,
                &process::revision(root)?,
            )?;
            println!(
                "Resuming {} reuses {:?} with builder image {} and epoch {}",
                resumption.directory.display(),
                resumption.completed,
                resumption.earlier.builder_image,
                resumption.earlier.source_date_epoch
            );
        }
        return Ok(());
    }
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return Err(TaskError("run the campaign on native Linux x86-64; emulation would distort training and benchmarks".into()));
    }
    // Without handlers a cancellation signal ends this process at once, and the
    // driver's process group and the build container it started keep running.
    let _signals = process::Signals::install()?;
    if arguments[0] == "rebenchmark" {
        return rounds::rebenchmark(root, config_path, config, &root.join(&arguments[2]));
    }
    let revision = process::revision(root)?;
    // A resumption is checked before anything is created, so a refusal leaves
    // no empty run directory behind.
    let resumption = match arguments[0].as_str() {
        "resume" => Some(resume::plan(
            root,
            &root.join(&arguments[2]),
            &config,
            &revision,
        )?),
        _ => None,
    };
    let directory = fresh_directory(root, &config.name)?;
    for kind in ["pgo", "bolt"] {
        if let Err(error) = fs::create_dir_all(directory.join(format!("raw/{kind}"))) {
            return Err(TaskError(format!(
                "cannot create profile directory: {error}"
            )));
        }
    }
    // Resumed stages reuse the earlier builder image, which embeds that run's epoch.
    let epoch = match &resumption {
        Some(resumption) => resumption.earlier.source_date_epoch.clone(),
        None => crate::release::source_date_epoch(root)?,
    };
    let mut state = State {
        root: root.to_path_buf(),
        directory,
        config,
        config_path,
        config_digest: String::new(),
        campaign_digest: String::new(),
        revision,
        image: String::new(),
        receipt: json!({"schema_version":1,"status":ReceiptStatus::Active,"stages":[]}),
    };
    state.config_digest = files::digest(&state.config_path)?;
    state.campaign_digest = files::digest(&state.config.campaign)?;
    state.receipt["revision"] = json!(state.revision);
    state.receipt["config_sha256"] = json!(state.config_digest);
    state.receipt["campaign_sha256"] = json!(state.campaign_digest);
    state.receipt["target_cpu"] = json!(state.config.target_cpu);
    state.receipt["source_date_epoch"] = json!(epoch);
    state.save()?;
    let outcome = match &resumption {
        Some(resumption) => resumption
            .adopt(&mut state)
            .and_then(|()| state.execute(&epoch, &resumption.completed)),
        None => state
            .prepare(&epoch)
            .and_then(|()| state.execute(&epoch, &[])),
    };
    state.finish(outcome, ReceiptStatus::Accepted, ReceiptStatus::Failed)?;
    println!(
        "Accepted PGO+BOLT artifact: {}",
        state.directory.join("dist/rust-be-template").display()
    );
    Ok(())
}

/// Creates `target/optimization/NAME`, refusing to reuse an earlier run.
pub(super) fn fresh_directory(root: &Path, name: &str) -> TaskResult<std::path::PathBuf> {
    let directory = root.join("target/optimization").join(name);
    let parent = match directory.parent() {
        Some(parent) => parent,
        None => return Err(TaskError("invalid run directory".into())),
    };
    match fs::create_dir_all(parent).and_then(|()| fs::create_dir(&directory)) {
        Ok(()) => {}
        Err(error) => {
            return Err(TaskError(format!(
                "cannot create fresh campaign; use a new name: {error}"
            )));
        }
    }
    match directory.canonicalize() {
        Ok(path) => Ok(path),
        Err(error) => Err(TaskError(format!("cannot resolve run directory: {error}"))),
    }
}

impl State {
    /// Exports the HTTP surface and builds the builder image for a fresh run.
    fn prepare(&mut self, epoch: &str) -> TaskResult<()> {
        // The inventory export runs a release build of its own; a signal that
        // arrived while the run directory was being set up stops it here.
        process::check_interrupted()?;
        inventory::export(&self.root, &self.directory.join("surface.json"))?;
        inventory::preflight(
            &self.root,
            &self.config.campaign,
            &self.directory.join("surface.json"),
        )?;
        self.image = container::prepare(&self.root, &self.directory, epoch, &self.config.name)?;
        self.receipt["builder_image"] = json!(self.image);
        self.receipt["toolchain_sha256"] =
            json!(files::digest(&self.directory.join("toolchain.txt"))?);
        self.receipt["packages_sha256"] =
            json!(files::digest(&self.directory.join("packages.txt"))?);
        Ok(())
    }

    /// Builds, trains and benchmarks every stage after the `completed` ones,
    /// which a resumed run copied with their coverage and, for the
    /// instrumented stage, its raw profiles.
    fn execute(&mut self, epoch: &str, completed: &[CompiledStage]) -> TaskResult<()> {
        self.check_inputs()?;
        for stage in [CompiledStage::Baseline, CompiledStage::Instrumented] {
            if completed.contains(&stage) {
                continue;
            }
            container::compile(
                &self.image,
                &self.directory,
                stage,
                &self.config.target_cpu,
                epoch,
            )?;
            self.record(stage.stage())?;
            self.train(stage.stage())?;
        }
        if !completed.contains(&CompiledStage::Pgo) {
            let profiles = artifacts::profiles(&self.directory, "pgo")?;
            container::merge_pgo(&self.image, &self.directory, &profiles)?;
            container::compile(
                &self.image,
                &self.directory,
                CompiledStage::Pgo,
                &self.config.target_cpu,
                epoch,
            )?;
            self.record(Stage::Pgo)?;
            self.train(Stage::Pgo)?;
        }
        let bolt_input = files::digest(&self.directory.join(Stage::Pgo.binary()))?;
        self.receipt["bolt_input_sha256"] = json!(bolt_input);
        artifacts::instrument_bolt(&self.image, &self.directory)?;
        self.train(Stage::BoltInstrumented)?;
        if files::digest(&self.directory.join(Stage::Pgo.binary()))? != bolt_input {
            return Err(TaskError(
                "BOLT input changed after profile collection".into(),
            ));
        }
        let profiles = artifacts::profiles(&self.directory, "bolt")?;
        artifacts::optimize_bolt(&self.image, &self.directory, &profiles)?;
        self.record(Stage::Bolt)?;
        self.train(Stage::Bolt)?;
        // All three stages are benchmarked together at the end, in rotated
        // rounds, rather than each right after its build: single runs taken
        // half an hour apart compared host drift as much as the binaries.
        self.benchmark_rounds()?;
        self.check_inputs()?;
        artifacts::publish(&self.root, &self.directory)?;
        self.receipt["artifact_sha256"] = json!(files::digest(
            &self.directory.join("dist/rust-be-template")
        )?);
        self.receipt["seed_sha256"] =
            json!(files::digest(&self.directory.join("dist/minecraft-seed"))?);
        Ok(())
    }

    /// Runs before and after every training and benchmark step: stops a
    /// cancelled campaign at the step boundary and rejects inputs that changed
    /// while it ran.
    pub(super) fn check_inputs(&self) -> TaskResult<()> {
        process::check_interrupted()?;
        if process::revision(&self.root)? != self.revision
            || files::digest(&self.config_path)? != self.config_digest
            || files::digest(&self.config.campaign)? != self.campaign_digest
        {
            return Err(TaskError(
                "source or campaign changed during optimization".into(),
            ));
        }
        Ok(())
    }
}
