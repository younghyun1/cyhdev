use serde_json::{Value, json};

use super::{
    resume::{self, Earlier, Recorded},
    state::{CompiledStage, Stage},
};
use crate::{TaskError, TaskResult};

/// A failed campaign's receipt after its baseline, with `changes` applied.
fn receipt(changes: Value) -> Value {
    let mut receipt = json!({
        "schema_version": 1,
        "status": "failed",
        "stages": [{"stage": "baseline", "binary_sha256": "baseline-digest"}],
        "revision": "1aa3013548fc320008bed1ce409bd56c7f5c8f34",
        "config_sha256": "config",
        "campaign_sha256": "campaign",
        "target_cpu": "znver3",
        "source_date_epoch": "1796597629",
        "builder_image": "sha256:builder",
        "toolchain_sha256": "toolchain",
        "packages_sha256": "packages"
    });
    if let (Some(receipt), Some(changes)) = (receipt.as_object_mut(), changes.as_object()) {
        for (key, value) in changes {
            receipt.insert(key.clone(), value.clone());
        }
    }
    receipt
}

fn earlier(changes: Value) -> TaskResult<Earlier> {
    serde_json::from_value(receipt(changes))
        .map_err(|error| TaskError(format!("synthetic receipt: {error}")))
}

fn recorded(names: &[&str]) -> Vec<Recorded> {
    names
        .iter()
        .map(|name| Recorded {
            stage: (*name).into(),
            binary_sha256: format!("{name}-digest"),
        })
        .collect()
}

#[test]
fn only_a_failed_campaign_for_the_same_cpu_is_resumed() -> TaskResult<()> {
    resume::eligible(&earlier(json!({}))?, "znver3")?;
    for changes in [
        json!({"status": "accepted"}),
        json!({"status": "active"}),
        json!({"kind": "rebenchmark"}),
        json!({"schema_version": 2}),
        json!({"revision": "HEAD"}),
        json!({"revision": "--output=/tmp/x"}),
    ] {
        assert!(
            resume::eligible(&earlier(changes.clone())?, "znver3").is_err(),
            "{changes}"
        );
    }
    assert!(resume::eligible(&earlier(json!({}))?, "znver4").is_err());
    // A run that stopped before its builder image existed has nothing to reuse.
    let mut partial = receipt(json!({}));
    if let Some(fields) = partial.as_object_mut() {
        fields.remove("builder_image");
    }
    assert!(serde_json::from_value::<Earlier>(partial).is_err());
    Ok(())
}

#[test]
fn only_orchestrator_and_prose_changes_keep_earlier_stages() {
    for path in [
        "tools/xtask/src/optimization/container.rs",
        "tools/xtask/Cargo.toml",
        "docs/plans/2026-11-03-pgo-bolt-rotated-benchmarks.md",
        "tools/optimization/README.md",
        "tools/AGENTS.md",
        "AGENTS.md",
        "CHANGELOG.md",
    ] {
        assert!(resume::orchestration(path), "{path}");
    }
    for path in [
        "Cargo.lock",
        "rust-be-template/src/main.rs",
        "rust-be-template/Dockerfile",
        "tools/optimization/coverage.json",
        "tools/optimization-fixtures/src/main.rs",
        "tools/xtaskish/src/main.rs",
        "solid-csr-spa-template/e2e/optimization/scenarios/browser.ts",
        "solid-csr-spa-template/src/notes.md",
        "vendor/eu5-location-filter",
        "build_pgo_and_bolt.sh",
    ] {
        assert!(!resume::orchestration(path), "{path}");
    }
}

#[test]
fn resumption_reuses_the_longest_trained_prefix_of_compiled_stages() {
    let trained = |_: CompiledStage, _: &str| Ok(());
    assert_eq!(
        resume::completed(&recorded(&["baseline"]), &trained),
        [CompiledStage::Baseline]
    );
    // BOLT stages are always redone, so a later failure still resumes after PGO.
    assert_eq!(
        resume::completed(
            &recorded(&["baseline", "instrumented", "pgo", "bolt"]),
            &trained
        ),
        CompiledStage::ORDER
    );
    assert!(resume::completed(&recorded(&["instrumented"]), &trained).is_empty());
    assert!(resume::completed(&[], &trained).is_empty());
    // A stage whose training is unconfirmed ends the sequence, even when a
    // later one would pass; each check sees its own recorded digest.
    let untrained = |stage: CompiledStage, digest: &str| {
        assert_eq!(digest, format!("{}-digest", stage.stage().name()));
        match stage {
            CompiledStage::Instrumented => Err(TaskError("incomplete coverage".into())),
            CompiledStage::Baseline | CompiledStage::Pgo => Ok(()),
        }
    };
    assert_eq!(
        resume::completed(&recorded(&["baseline", "instrumented", "pgo"]), &untrained),
        [CompiledStage::Baseline]
    );
}

#[test]
fn a_resumed_stage_carries_its_binaries_coverage_and_elf_receipt() {
    assert_eq!(
        resume::stage_files(Stage::Baseline),
        [
            "baseline-rust-be-template",
            "baseline-minecraft-seed",
            "baseline-coverage.json",
            "baseline-rust-be-template-elf.json"
        ]
    );
    assert_eq!(
        resume::stage_files(Stage::Instrumented)[1],
        "instrumented-minecraft-seed"
    );
}
