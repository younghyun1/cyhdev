//! Campaign state persisted only after successful stage transitions, and the
//! closed sets of stages and receipt statuses that state records.

use std::{fmt, path::PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{TaskError, TaskResult};

use super::{config::Config, files};

/// A backend binary the campaign builds, trains or measures.
///
/// The names are part of the run directory's layout, of the environment the
/// drivers receive and of the reports they write back, so each is spelled
/// once here instead of at every use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Baseline,
    Instrumented,
    Pgo,
    BoltInstrumented,
    Bolt,
}

impl Stage {
    /// Stages every campaign compares, in the first round's order.
    pub const BENCHMARKED: [Self; 3] = [Self::Baseline, Self::Pgo, Self::Bolt];

    /// `(reference, candidate)`: each candidate must not regress against its reference.
    pub const COMPARISONS: [(Self, Self); 3] = [
        (Self::Baseline, Self::Pgo),
        (Self::Baseline, Self::Bolt),
        (Self::Pgo, Self::Bolt),
    ];

    /// The stage as drivers, reports and file names spell it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Instrumented => "instrumented",
            Self::Pgo => "pgo",
            Self::BoltInstrumented => "bolt-instrumented",
            Self::Bolt => "bolt",
        }
    }

    /// File name of this stage's backend binary in the run directory.
    pub const fn binary(self) -> &'static str {
        match self {
            Self::Baseline => "baseline-rust-be-template",
            Self::Instrumented => "instrumented-rust-be-template",
            Self::Pgo => "pgo-rust-be-template",
            Self::BoltInstrumented => "bolt-instrumented-rust-be-template",
            Self::Bolt => "bolt-rust-be-template",
        }
    }

    /// The stage whose Minecraft seed worker runs beside this backend. BOLT
    /// rewrites only the backend binary, so both BOLT stages run the worker
    /// that was compiled with the PGO profile.
    pub const fn seed(self) -> Self {
        match self {
            Self::Baseline => Self::Baseline,
            Self::Instrumented => Self::Instrumented,
            Self::Pgo | Self::BoltInstrumented | Self::Bolt => Self::Pgo,
        }
    }

    /// File name of the seed worker that runs beside this backend.
    pub const fn seed_binary(self) -> &'static str {
        match self.seed() {
            Self::Baseline => "baseline-minecraft-seed",
            Self::Instrumented => "instrumented-minecraft-seed",
            Self::Pgo | Self::BoltInstrumented | Self::Bolt => "pgo-minecraft-seed",
        }
    }

    /// Whether running this stage writes the raw profiles the PGO build reads.
    pub const fn collects_pgo_profile(self) -> bool {
        matches!(self, Self::Instrumented)
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// The stages produced by compiling the workspace. The BOLT stages rewrite
/// the PGO binary instead, so no compiler flags exist for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CompiledStage {
    Baseline,
    Instrumented,
    Pgo,
}

impl CompiledStage {
    /// Every compiled stage, in build order.
    pub const ORDER: [Self; 3] = [Self::Baseline, Self::Instrumented, Self::Pgo];

    pub const fn stage(self) -> Stage {
        match self {
            Self::Baseline => Stage::Baseline,
            Self::Instrumented => Stage::Instrumented,
            Self::Pgo => Stage::Pgo,
        }
    }
}

/// Lifecycle of `receipt.json`. A campaign leaves `Active` for `Accepted` or
/// `Failed`; a re-benchmark leaves it for `WithinBudget`, `Regressed`, or
/// `Failed` when its rounds stopped before anything was compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ReceiptStatus {
    Active,
    Accepted,
    Failed,
    WithinBudget,
    Regressed,
}

pub(super) struct State {
    pub root: PathBuf,
    pub directory: PathBuf,
    pub config: Config,
    pub config_path: PathBuf,
    pub config_digest: String,
    pub campaign_digest: String,
    pub revision: String,
    pub image: String,
    pub receipt: Value,
}

impl State {
    /// Appends a stage and the digest of its backend binary to the receipt.
    pub(super) fn record(&mut self, stage: Stage) -> TaskResult<()> {
        let digest = files::digest(&self.directory.join(stage.binary()))?;
        let stages = match self.receipt["stages"].as_array_mut() {
            Some(stages) => stages,
            None => return Err(TaskError("invalid internal receipt".into())),
        };
        stages.push(json!({"stage": stage.name(), "binary_sha256": digest}));
        self.save()
    }

    pub(super) fn save(&self) -> TaskResult<()> {
        files::write_json(&self.directory.join("receipt.json"), &self.receipt)
    }

    /// Records how the work ended and returns its own outcome.
    ///
    /// The receipt is written last, typically on a disk that already holds
    /// three build trees. If that write fails, the error says so and still
    /// carries the outcome, which is the one the operator has to act on.
    pub(super) fn finish(
        &mut self,
        outcome: TaskResult<()>,
        succeeded: ReceiptStatus,
        failed: ReceiptStatus,
    ) -> TaskResult<()> {
        let status = if outcome.is_ok() { succeeded } else { failed };
        self.finish_as(status, outcome)
    }

    /// Records `status` and returns the work's own outcome, as [`Self::finish`]
    /// does, for work whose status depends on more than success or failure.
    pub(super) fn finish_as(
        &mut self,
        status: ReceiptStatus,
        outcome: TaskResult<()>,
    ) -> TaskResult<()> {
        self.receipt["status"] = json!(status);
        match (outcome, self.save()) {
            (outcome, Ok(())) => outcome,
            (Ok(()), Err(save)) => Err(TaskError(format!(
                "the work completed, but its receipt could not be written: {save}"
            ))),
            (Err(error), Err(save)) => Err(TaskError(format!(
                "{error}; in addition, the receipt could not record this: {save}"
            ))),
        }
    }
}
