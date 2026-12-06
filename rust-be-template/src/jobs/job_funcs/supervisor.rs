//! Keeps a scheduler loop alive across panics and unexpected returns.

use std::{future::Future, time::Duration};

use tracing::error;

/// Delay before the first restart of a failed scheduler, and after one that had been healthy.
const INITIAL_RESTART_DELAY: Duration = Duration::from_secs(1);
/// Ceiling for the doubling restart delay.
const MAX_RESTART_DELAY: Duration = Duration::from_secs(60);
/// A scheduler that ran this long before failing starts over from the initial delay.
const HEALTHY_RUN: Duration = Duration::from_secs(60);

/// Restart delay for a scheduler that just failed after running for `ran_for`.
///
/// `previous` is the delay used before its last start. Quick repeated failures double
/// it up to [`MAX_RESTART_DELAY`]; a failure after a healthy run starts over, so one
/// crash a day does not inherit the ceiling reached during an earlier outage.
fn restart_delay(previous: Option<Duration>, ran_for: Duration) -> Duration {
    match previous {
        Some(previous) if ran_for <= HEALTHY_RUN => {
            previous.saturating_mul(2).min(MAX_RESTART_DELAY)
        }
        Some(_) | None => INITIAL_RESTART_DELAY,
    }
}

/// Spawn a supervised scheduler loop.
///
/// Each periodic scheduler is itself an infinite loop, so the spawned task IS the
/// job. If it panics (or returns unexpectedly), the job would silently stop forever.
/// `supervise` owns the `JoinHandle`, logs the failure, and restarts the scheduler
/// after the delay from [`restart_delay`].
///
/// `make` is a factory that rebuilds the scheduler future on each attempt.
pub(super) fn supervise<F, Fut>(name: &'static str, make: F)
where
    F: Fn() -> Fut + Send + 'static,
    Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
{
    tokio::spawn(async move {
        let mut previous_delay = None;
        loop {
            let started = tokio::time::Instant::now();
            // Run the scheduler in its own task so a panic surfaces as a join error
            // instead of unwinding the supervisor.
            match tokio::spawn(make()).await {
                Ok(Ok(())) => {
                    error!(
                        task = name,
                        "scheduler loop returned unexpectedly; restarting"
                    )
                }
                Ok(Err(e)) => {
                    error!(task = name, error = ?e, "scheduler exited with error; restarting")
                }
                Err(join_err) => {
                    error!(task = name, error = %join_err, "scheduler task panicked/aborted; restarting")
                }
            }
            let delay = restart_delay(previous_delay, started.elapsed());
            tokio::time::sleep(delay).await;
            previous_delay = Some(delay);
        }
    });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{HEALTHY_RUN, INITIAL_RESTART_DELAY, MAX_RESTART_DELAY, restart_delay};

    #[test]
    fn quick_failures_back_off_and_a_healthy_run_starts_over() {
        let quick = Duration::from_millis(5);
        let mut delay = restart_delay(None, quick);
        assert_eq!(delay, INITIAL_RESTART_DELAY);
        for expected_seconds in [2, 4, 8, 16, 32, 60, 60] {
            delay = restart_delay(Some(delay), quick);
            assert_eq!(delay, Duration::from_secs(expected_seconds));
        }
        assert_eq!(delay, MAX_RESTART_DELAY);
        // Exactly the threshold still counts as a quick failure.
        assert_eq!(restart_delay(Some(delay), HEALTHY_RUN), MAX_RESTART_DELAY);
        assert_eq!(
            restart_delay(Some(delay), HEALTHY_RUN + Duration::from_secs(1)),
            INITIAL_RESTART_DELAY
        );
    }
}
