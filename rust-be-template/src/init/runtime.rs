//! Runtime construction with a bounded process exit.
//!
//! Dropping a Tokio runtime waits for every running `spawn_blocking` closure, without
//! limit. Image encodes, log compression, and index work run that way and can take
//! minutes, so a restart could leave the process alive with both listeners already
//! closed until the supervisor killed it. [`run_to_completion`] gives that work a
//! fixed grace once the server future has returned and then abandons it; the process
//! ends when `main` returns. The request behind an abandoned closure was already cut
//! by the drain, staging directories are swept at the next start, and a partly
//! compressed log is redone by the next daily run.

use std::{future::Future, time::Duration};

use tracing::info;

/// Time allowed for running blocking closures after the listeners have drained and
/// the shutdown hooks have run.
pub const BLOCKING_EXIT_GRACE: Duration = Duration::from_secs(3);

/// Runs `future` on a new multi-thread runtime, then stops the runtime within
/// `blocking_grace` instead of waiting for blocking work to finish.
///
/// The error is the runtime failing to start; the future's own outcome is returned
/// unchanged.
pub fn run_to_completion<F>(future: F, blocking_grace: Duration) -> std::io::Result<F::Output>
where
    F: Future,
{
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let output = runtime.block_on(future);
    info!(
        grace_ms = blocking_grace.as_millis(),
        "Runtime stopping; blocking work still running after the grace is abandoned"
    );
    runtime.shutdown_timeout(blocking_grace);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };

    use super::run_to_completion;

    #[test]
    fn exit_abandons_blocking_work_that_outlives_the_grace() {
        let release = Arc::new(AtomicBool::new(false));
        let worker_release = Arc::clone(&release);
        let grace = Duration::from_millis(200);
        let started = Instant::now();
        let outcome = run_to_completion(
            async move {
                tokio::task::spawn_blocking(move || {
                    // Stands in for an encode that outlives shutdown. The cap only
                    // keeps a failing run from leaving the thread behind for good.
                    let give_up = Instant::now() + Duration::from_secs(30);
                    while !worker_release.load(Ordering::Acquire) && Instant::now() < give_up {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                });
                // Let the closure start so the pool has a busy thread at shutdown.
                tokio::time::sleep(Duration::from_millis(20)).await;
                7_u8
            },
            grace,
        );
        let elapsed = started.elapsed();
        release.store(true, Ordering::Release);
        assert!(matches!(outcome, Ok(7)));
        assert!(elapsed >= grace, "returned after {elapsed:?}");
        assert!(
            elapsed < grace + Duration::from_secs(1),
            "returned after {elapsed:?}"
        );
    }

    #[test]
    fn exit_is_immediate_without_blocking_work() {
        let started = Instant::now();
        let outcome = run_to_completion(async { "done" }, Duration::from_secs(30));
        assert!(matches!(outcome, Ok("done")));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
