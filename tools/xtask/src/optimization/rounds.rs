//! Rotated benchmark rounds and the stage comparisons that decide acceptance.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use super::{
    campaign,
    config::Config,
    files, measurement, process,
    state::{ReceiptStatus, Stage, State},
};
use crate::{TaskError, TaskResult};

/// Binaries a re-benchmark copies from an earlier run: every compared
/// backend, then each distinct seed worker those backends run beside.
pub(super) fn binaries() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = Stage::BENCHMARKED
        .iter()
        .map(|stage| stage.binary())
        .collect();
    for stage in Stage::BENCHMARKED {
        let seed = stage.seed_binary();
        if !names.contains(&seed) {
            names.push(seed);
        }
    }
    names
}

/// Stage order for a zero-based round. Rotating by one stage per round puts
/// every stage first, second and last once in each group of three rounds, so
/// position within a round favors none of them.
pub(super) fn order(round: usize) -> [Stage; 3] {
    let mut stages = Stage::BENCHMARKED;
    stages.rotate_left(round % Stage::BENCHMARKED.len());
    stages
}

impl State {
    /// Benchmarks every stage in rotated rounds and fails when a candidate
    /// exceeds its budget.
    pub(super) fn benchmark_rounds(&mut self) -> TaskResult<()> {
        let regressions = self.measure_rounds()?;
        self.within_budget(&regressions)
    }

    /// Benchmarks every stage in rotated rounds, records per-round medians and
    /// paired ratios, and returns the comparisons that exceeded their budget.
    fn measure_rounds(&mut self) -> TaskResult<Vec<String>> {
        self.receipt["benchmark_host"] = host_power();
        let rounds = self.config.benchmark_rounds;
        let mut summaries = Vec::with_capacity(rounds);
        for round in 1..=rounds {
            let mut summary = serde_json::Map::new();
            for stage in order(round - 1) {
                self.benchmark(stage, round)?;
                let medians = measurement::summary(&self.measurement(stage, round)?)?;
                println!(
                    "Round {round} {stage}: {:.0} requests/s, p95 {:.3} ms, p99 {:.3} ms",
                    medians.requests_per_second, medians.p95_ms, medians.p99_ms
                );
                summary.insert(stage.name().to_owned(), json!(medians));
            }
            summaries.push(Value::Object(summary));
        }
        self.receipt["benchmark_rounds"] = json!(summaries);
        let mut regressions = Vec::new();
        for (reference, candidate) in Stage::COMPARISONS {
            let mut pairs = Vec::with_capacity(rounds);
            for round in 1..=rounds {
                pairs.push((
                    self.measurement(reference, round)?,
                    self.measurement(candidate, round)?,
                ));
            }
            let ratios = measurement::ratios(&pairs)?;
            let accepted = measurement::within(
                &ratios,
                self.config.maximum_latency_ratio,
                self.config.minimum_throughput_ratio,
            );
            println!(
                "{candidate} vs {reference}: throughput {:.3}x, p95 {:.3}x, p99 {:.3}x (median of {rounds} paired rounds){}",
                ratios.throughput,
                ratios.p95,
                ratios.p99,
                if accepted { "" } else { ", beyond budget" }
            );
            self.receipt["comparisons"][format!("{candidate}_vs_{reference}")] =
                json!({"ratios": ratios, "accepted": accepted});
            if !accepted {
                regressions.push(format!("{candidate} vs {reference}"));
            }
        }
        self.save()?;
        Ok(regressions)
    }

    fn within_budget(&self, regressions: &[String]) -> TaskResult<()> {
        if regressions.is_empty() {
            Ok(())
        } else {
            Err(TaskError(format!(
                "{} regresses beyond budgets; per-round medians are in {}",
                regressions.join(" and "),
                self.directory.join("receipt.json").display()
            )))
        }
    }
}

/// Records the CPU frequency policy and warns when it is not performance.
/// Under a balanced policy, clocks and idle states follow load, which makes
/// closed-loop loopback benchmarks noisier; rotation cancels slow drift, not
/// that noise.
fn host_power() -> Value {
    let read = |name: &str| {
        fs::read_to_string(Path::new("/sys/devices/system/cpu/cpu0/cpufreq").join(name))
            .ok()
            .map(|value| value.trim().to_owned())
    };
    let governor = read("scaling_governor");
    let preference = read("energy_performance_preference");
    // amd-pstate and intel_pstate in active mode keep the powersave governor
    // and express the performance profile through the energy preference.
    if governor.as_deref() != Some("performance") && preference.as_deref() != Some("performance") {
        println!(
            "Warning: CPU frequency policy is {} with energy preference {}; `powerprofilesctl set performance` gives steadier benchmarks",
            governor.as_deref().unwrap_or("unknown"),
            preference.as_deref().unwrap_or("unknown")
        );
    }
    json!({"governor": governor, "energy_performance_preference": preference})
}

/// Re-measures an earlier run's binaries in rotated rounds without compiling,
/// writing reports and a receipt to the fresh run directory the config names.
pub(super) fn rebenchmark(
    root: &Path,
    config_path: PathBuf,
    config: Config,
    previous: &Path,
) -> TaskResult<()> {
    let revision = process::revision(root)?;
    let previous = match previous.canonicalize() {
        Ok(path) => path,
        Err(error) => {
            return Err(TaskError(format!(
                "cannot resolve the earlier run {}: {error}",
                previous.display()
            )));
        }
    };
    let binaries = binaries();
    if let Some(missing) = binaries.iter().find(|name| !previous.join(name).is_file()) {
        return Err(TaskError(format!(
            "earlier run {} has no {missing}",
            previous.display()
        )));
    }
    let directory = campaign::fresh_directory(root, &config.name)?;
    for name in binaries {
        if let Err(error) = fs::copy(previous.join(name), directory.join(name)) {
            return Err(TaskError(format!("cannot copy {name}: {error}")));
        }
    }
    let mut state = State {
        root: root.to_path_buf(),
        directory,
        config_digest: files::digest(&config_path)?,
        campaign_digest: files::digest(&config.campaign)?,
        config,
        config_path,
        revision,
        image: String::new(),
        receipt: json!({"schema_version":1,"status":ReceiptStatus::Active,"kind":"rebenchmark","source_run":previous.display().to_string(),"stages":[]}),
    };
    state.receipt["revision"] = json!(state.revision);
    state.receipt["config_sha256"] = json!(state.config_digest);
    state.receipt["campaign_sha256"] = json!(state.campaign_digest);
    for stage in Stage::BENCHMARKED {
        state.record(stage)?;
    }
    conclude_rebenchmark(&mut state)
}

/// Runs a re-benchmark's rounds and records how they ended.
pub(super) fn conclude_rebenchmark(state: &mut State) -> TaskResult<()> {
    let measured = state.measure_rounds();
    let status = rebenchmark_status(&measured);
    let outcome = match measured {
        Ok(regressions) => state.within_budget(&regressions),
        Err(error) => Err(error),
    };
    state.finish_as(status, outcome)
}

/// How a re-benchmark ends. Only a comparison beyond budget is a regression;
/// rounds that stopped early, cancelled or with a failed driver, compared
/// nothing, so they record a failure.
pub(super) fn rebenchmark_status(measured: &TaskResult<Vec<String>>) -> ReceiptStatus {
    match measured {
        Ok(regressions) if regressions.is_empty() => ReceiptStatus::WithinBudget,
        Ok(_) => ReceiptStatus::Regressed,
        Err(_) => ReceiptStatus::Failed,
    }
}
