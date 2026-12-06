//! Live driver execution with exact artifact and campaign identities.

use std::process::Command;

use super::{
    artifacts, coverage, files, measurement, process,
    state::{Stage, State},
};
use crate::{TaskError, TaskResult};

impl State {
    fn command(&self, arguments: &[String], stage: Stage) -> TaskResult<Command> {
        let binary = self.directory.join(stage.binary());
        let mut command = Command::new(&arguments[0]);
        command
            .args(&arguments[1..])
            .current_dir(&self.root)
            .env("CYHDEV_OPT_MODE", "training")
            .env("CYHDEV_OPT_STAGE", stage.name())
            .env("CYHDEV_OPT_RUN", &self.directory)
            .env("CYHDEV_OPT_CAMPAIGN", &self.config.campaign)
            .env("CYHDEV_OPT_RUNTIME", &self.config.runtime_directory)
            .env("CYHDEV_BINARY", &binary)
            .env("CYHDEV_BINARY_SHA256", files::digest(&binary)?)
            .env(
                "CYHDEV_SEED_BINARY",
                self.directory.join(stage.seed_binary()),
            )
            .env("CYHDEV_CAMPAIGN_SHA256", &self.campaign_digest)
            .env(
                "CYHDEV_COVERAGE_REPORT",
                self.directory.join(format!("{stage}-coverage.json")),
            )
            .env(
                "CYHDEV_BENCHMARK_REPORT",
                self.directory.join(format!("{stage}-benchmark.json")),
            );
        if stage.collects_pgo_profile() {
            command.env(
                "LLVM_PROFILE_FILE",
                self.directory.join("raw/pgo/%m-%p.profraw"),
            );
        } else {
            command.env_remove("LLVM_PROFILE_FILE");
        }
        Ok(command)
    }

    pub(super) fn train(&mut self, stage: Stage) -> TaskResult<()> {
        self.check_inputs()?;
        println!("Optimization campaign: {stage} successful coverage");
        let binary = self.directory.join(stage.binary());
        let digest = files::digest(&binary)?;
        process::bounded(
            &mut self.command(&self.config.training_command, stage)?,
            self.config.timeout_seconds,
        )?;
        if files::digest(&binary)? != digest {
            return Err(TaskError("driver changed its binary".into()));
        }
        coverage::verify(
            &self.root,
            &self.directory,
            stage.name(),
            &binary,
            &self.config.campaign,
        )?;
        if stage.collects_pgo_profile()
            && !artifacts::profiles(&self.directory, "pgo")?
                .iter()
                .any(|path| {
                    path.rsplit('/')
                        .next()
                        .is_some_and(|name| name.starts_with("default_"))
                })
        {
            return Err(TaskError(
                "prediction worker did not flush its compiled-default PGO profile".into(),
            ));
        }
        self.check_inputs()
    }

    fn benchmark_report(&self, stage: Stage, round: usize) -> std::path::PathBuf {
        self.directory
            .join(format!("{stage}-benchmark-round-{round}.json"))
    }

    pub(super) fn measurement(
        &self,
        stage: Stage,
        round: usize,
    ) -> TaskResult<measurement::Measurement> {
        files::read_json(&self.benchmark_report(stage, round), 1024 * 1024)
    }

    /// Runs one stage's repeated benchmark for one rotated round.
    pub(super) fn benchmark(&self, stage: Stage, round: usize) -> TaskResult<()> {
        self.check_inputs()?;
        println!("Optimization campaign: {stage} repeated benchmark, round {round}");
        let binary = self.directory.join(stage.binary());
        let digest = files::digest(&binary)?;
        process::bounded(
            self.command(&self.config.benchmark_command, stage)?
                .env("CYHDEV_OPT_MODE", "benchmark")
                .env("CYHDEV_OPT_BENCHMARK_ROUND", round.to_string())
                .env(
                    "CYHDEV_BENCHMARK_REPORT",
                    self.benchmark_report(stage, round),
                ),
            self.config.timeout_seconds,
        )?;
        if files::digest(&binary)? != digest {
            return Err(TaskError("benchmark changed its binary".into()));
        }
        measurement::validate(&self.measurement(stage, round)?, stage.name(), &digest)?;
        self.check_inputs()
    }
}
