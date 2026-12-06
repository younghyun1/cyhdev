//! The stage and receipt names are a contract with the run directory layout,
//! the browser driver and earlier receipts, so each is pinned to its literal.

use std::{fs, path::PathBuf};

use serde_json::json;

use super::{
    config::Config,
    rounds,
    state::{CompiledStage, ReceiptStatus, Stage, State},
};
use crate::TaskError;

#[test]
fn every_stage_keeps_its_name_binary_and_seed_worker() {
    let expected = [
        (
            Stage::Baseline,
            "baseline",
            "baseline-rust-be-template",
            Stage::Baseline,
            "baseline-minecraft-seed",
        ),
        (
            Stage::Instrumented,
            "instrumented",
            "instrumented-rust-be-template",
            Stage::Instrumented,
            "instrumented-minecraft-seed",
        ),
        (
            Stage::Pgo,
            "pgo",
            "pgo-rust-be-template",
            Stage::Pgo,
            "pgo-minecraft-seed",
        ),
        (
            Stage::BoltInstrumented,
            "bolt-instrumented",
            "bolt-instrumented-rust-be-template",
            Stage::Pgo,
            "pgo-minecraft-seed",
        ),
        (
            Stage::Bolt,
            "bolt",
            "bolt-rust-be-template",
            Stage::Pgo,
            "pgo-minecraft-seed",
        ),
    ];
    for (stage, name, binary, seed, seed_binary) in expected {
        assert_eq!(stage.name(), name);
        assert_eq!(stage.to_string(), name);
        assert_eq!(stage.binary(), binary);
        assert_eq!(stage.seed(), seed, "{name}");
        assert_eq!(stage.seed_binary(), seed_binary);
        assert_eq!(
            stage.collects_pgo_profile(),
            name == "instrumented",
            "{name}"
        );
    }
}

#[test]
fn compiled_stages_are_the_three_the_compiler_builds() {
    let names = [
        CompiledStage::Baseline,
        CompiledStage::Instrumented,
        CompiledStage::Pgo,
    ]
    .map(|stage| stage.stage().name());
    assert_eq!(names, ["baseline", "instrumented", "pgo"]);
}

#[test]
fn benchmarked_stages_comparisons_and_copied_binaries_are_unchanged() {
    assert_eq!(
        Stage::BENCHMARKED.map(Stage::name),
        ["baseline", "pgo", "bolt"]
    );
    assert_eq!(
        Stage::COMPARISONS.map(|(reference, candidate)| format!("{candidate}_vs_{reference}")),
        ["pgo_vs_baseline", "bolt_vs_baseline", "bolt_vs_pgo"]
    );
    assert_eq!(
        rounds::binaries(),
        [
            "baseline-rust-be-template",
            "pgo-rust-be-template",
            "bolt-rust-be-template",
            "baseline-minecraft-seed",
            "pgo-minecraft-seed",
        ]
    );
}

#[test]
fn receipt_statuses_serialize_to_the_recorded_words() {
    let words = [
        (ReceiptStatus::Active, "active"),
        (ReceiptStatus::Accepted, "accepted"),
        (ReceiptStatus::Failed, "failed"),
        (ReceiptStatus::WithinBudget, "within_budget"),
        (ReceiptStatus::Regressed, "regressed"),
    ];
    for (status, word) in words {
        assert_eq!(json!(status), json!(word));
    }
    let receipt = json!({"schema_version":1,"status":ReceiptStatus::Active,"stages":[]});
    assert_eq!(
        receipt.to_string(),
        r#"{"schema_version":1,"status":"active","stages":[]}"#
    );
}

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "cyhdev-optimization-state-{name}-{}",
            std::process::id()
        ));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("state fixture cleanup failed: {error}");
        }
    }
}

fn state(directory: PathBuf) -> State {
    State {
        root: directory.clone(),
        directory,
        config: Config {
            schema_version: 1,
            name: "synthetic".into(),
            target_cpu: "x86-64".into(),
            runtime_directory: PathBuf::new(),
            campaign: PathBuf::new(),
            training_command: Vec::new(),
            benchmark_command: Vec::new(),
            timeout_seconds: 1,
            maximum_latency_ratio: 1.05,
            minimum_throughput_ratio: 0.98,
            benchmark_rounds: 3,
        },
        config_path: PathBuf::new(),
        config_digest: String::new(),
        campaign_digest: String::new(),
        revision: String::new(),
        image: String::new(),
        receipt: json!({"schema_version":1,"status":ReceiptStatus::Active,"stages":[]}),
    }
}

fn recorded_status(state: &State) -> Result<String, Box<dyn std::error::Error>> {
    let receipt: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(state.directory.join("receipt.json"))?)?;
    Ok(receipt["status"].as_str().unwrap_or_default().to_owned())
}

#[test]
fn finishing_records_the_status_and_returns_the_outcome() -> Result<(), Box<dyn std::error::Error>>
{
    let fixture = Fixture::new("finish")?;
    let mut state = state(fixture.0.clone());
    state.finish(Ok(()), ReceiptStatus::Accepted, ReceiptStatus::Failed)?;
    assert_eq!(recorded_status(&state)?, "accepted");

    let failure = state.finish(
        Err(TaskError("synthetic stage failure".into())),
        ReceiptStatus::WithinBudget,
        ReceiptStatus::Regressed,
    );
    assert_eq!(
        failure.map_err(|error| error.to_string()),
        Err("synthetic stage failure".to_owned())
    );
    assert_eq!(recorded_status(&state)?, "regressed");
    Ok(())
}

/// Only a comparison beyond budget is a regression. A re-benchmark whose rounds
/// stopped, by cancellation or a failed driver, measured nothing.
#[test]
fn a_rebenchmark_that_stopped_early_records_a_failure() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(
        rounds::rebenchmark_status(&Ok(Vec::new())),
        ReceiptStatus::WithinBudget
    );
    assert_eq!(
        rounds::rebenchmark_status(&Ok(vec!["bolt vs pgo".to_owned()])),
        ReceiptStatus::Regressed
    );
    assert_eq!(
        rounds::rebenchmark_status(&Err(TaskError("campaign interrupted".into()))),
        ReceiptStatus::Failed
    );

    // The fixture is no clean checkout, so the first round stops at its input check.
    let fixture = Fixture::new("rebenchmark")?;
    let mut state = state(fixture.0.clone());
    assert!(rounds::conclude_rebenchmark(&mut state).is_err());
    assert_eq!(recorded_status(&state)?, "failed");
    Ok(())
}

/// A receipt that cannot be written must not replace the reason the campaign
/// failed, which is the error the operator has to act on.
#[test]
fn unwritable_receipt_keeps_the_campaign_error() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new("unwritable")?;
    let mut state = state(fixture.0.join("missing-directory"));
    let message = match state.finish(
        Err(TaskError("synthetic stage failure".into())),
        ReceiptStatus::Accepted,
        ReceiptStatus::Failed,
    ) {
        Ok(()) => String::new(),
        Err(error) => error.to_string(),
    };
    assert!(
        message.starts_with("synthetic stage failure; "),
        "{message}"
    );
    assert!(message.contains("cannot create receipt"), "{message}");

    let message = match state.finish(Ok(()), ReceiptStatus::Accepted, ReceiptStatus::Failed) {
        Ok(()) => String::new(),
        Err(error) => error.to_string(),
    };
    assert!(message.contains("completed"), "{message}");
    assert!(message.contains("cannot create receipt"), "{message}");
    Ok(())
}

#[test]
fn recording_a_stage_appends_its_name_and_binary_digest() -> Result<(), Box<dyn std::error::Error>>
{
    let fixture = Fixture::new("record")?;
    fs::write(fixture.0.join("pgo-rust-be-template"), b"abc")?;
    let mut state = state(fixture.0.clone());
    state.record(Stage::Pgo)?;
    assert_eq!(
        state.receipt["stages"],
        json!([{"stage":"pgo","binary_sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}])
    );
    assert!(state.record(Stage::Bolt).is_err());
    Ok(())
}
