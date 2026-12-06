//! One scheduler loop shared by every cadence.
//!
//! Each iteration asks for the first mark strictly after both the wall clock and the
//! previous mark, sleeps until it, runs the job, and logs the mark that was scheduled.
//! Deriving every mark from the clock means a slow run or a clock step skips marks
//! instead of leaving the loop behind for good, and comparing with the previous mark
//! means a wall clock that lags the monotonic sleep cannot run one mark twice. A
//! clock set back by a period or more is followed instead of waited out.

use std::{future::Future, time::Duration};

use jiff::Timestamp;
use tracing::{Level, error, info, trace, warn};

use super::{
    every_day::next_scheduled_day_mark, every_hour::next_scheduled_hour_mark,
    every_minute::next_scheduled_minute_mark, every_second::next_scheduled_second_mark,
};
use crate::util::time::{duration_formatter::format_duration, utc::delay_until};

/// Longest wait before retrying a mark that could not be computed.
const MARK_RETRY_DELAY: Duration = Duration::from_secs(10);
/// Longest gap between two "still running" warnings for one watched run.
const WATCH_MAX_REPORT_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Level of the line recorded for a run that finished before its next mark.
///
/// The log file admits the backend's DEBUG events, and a job that runs every second would
/// add 86,400 lines a day to it, so the routine line of a sub-minute job is TRACE. Slow,
/// overrunning, and cancelled runs are still reported at WARN and ERROR.
pub(crate) const fn completed_run_level(period: Duration) -> Level {
    if period.as_secs() < 60 {
        Level::TRACE
    } else {
        Level::INFO
    }
}

/// When a job runs, as an offset into each UTC second, minute, hour, or day.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cadence {
    EverySecond { millisecond: u32, microsecond: u32 },
    EveryMinute { second: u32, millisecond: u32 },
    EveryHour { minute: u32, second: u32 },
    EveryDay { hour: u32, minute: u32, second: u32 },
}

impl Cadence {
    /// Distance between two consecutive marks.
    pub const fn period(self) -> Duration {
        match self {
            Self::EverySecond { .. } => Duration::from_secs(1),
            Self::EveryMinute { .. } => Duration::from_secs(60),
            Self::EveryHour { .. } => Duration::from_secs(60 * 60),
            Self::EveryDay { .. } => Duration::from_secs(24 * 60 * 60),
        }
    }

    /// The first mark strictly after `after`.
    pub fn next_mark(self, after: Timestamp) -> anyhow::Result<Timestamp> {
        match self {
            Self::EverySecond {
                millisecond,
                microsecond,
            } => next_scheduled_second_mark(after, millisecond, microsecond),
            Self::EveryMinute {
                second,
                millisecond,
            } => next_scheduled_minute_mark(after, second, millisecond),
            Self::EveryHour { minute, second } => next_scheduled_hour_mark(after, minute, second),
            Self::EveryDay {
                hour,
                minute,
                second,
            } => next_scheduled_day_mark(after, hour, minute, second),
        }
    }
}

/// What the scheduler does about a run that does not finish.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunLimit {
    /// Drop the run at this deadline and go on to the next mark. Only for jobs that
    /// are safe to abandon at any await, such as retries over a durable ledger.
    Cancel(Duration),
    /// Never drop the run; warn once it has been in flight this long, then at
    /// doubling intervals. For jobs that settle in-memory state after an await, where
    /// dropping the run would lose or double count work, and whose waits are local or
    /// already bounded by the database pool and statement timeouts.
    Watch(Duration),
}

/// A named job with its schedule and run limit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeriodicJob {
    pub name: &'static str,
    pub cadence: Cadence,
    pub limit: RunLimit,
}

/// Wall time and sleeping, replaceable so the loop can be driven by a test clock.
pub(crate) trait SchedulerClock: Send + Sync {
    fn now(&self) -> Timestamp;
    fn sleep(&self, delay: Duration) -> impl Future<Output = ()> + Send;
}

/// The system clock and Tokio's timer.
pub(crate) struct WallClock;

impl SchedulerClock for WallClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    fn sleep(&self, delay: Duration) -> impl Future<Output = ()> + Send {
        tokio::time::sleep(delay)
    }
}

/// How one run ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RunEnd {
    Completed,
    /// Dropped at its [`RunLimit::Cancel`] deadline.
    TimedOut,
}

/// Result of one scheduler iteration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Tick {
    Ran {
        mark: Timestamp,
        end: RunEnd,
        /// The run was still going when the following mark came due.
        overran: bool,
    },
    /// The next mark could not be computed; the loop waited and will retry.
    MarkUnavailable,
}

/// Scheduling state for one job: its settings, clock, and the last mark it ran.
pub(crate) struct Scheduler<C> {
    job: PeriodicJob,
    clock: C,
    last_mark: Option<Timestamp>,
}

impl<C: SchedulerClock> Scheduler<C> {
    pub(crate) fn new(job: PeriodicJob, clock: C) -> Self {
        Self {
            job,
            clock,
            last_mark: None,
        }
    }

    /// Waits for the next mark and runs `task` once.
    pub(crate) async fn tick<F, Fut>(&mut self, task: &F) -> Tick
    where
        F: Fn() -> Fut,
        Fut: Future<Output = ()>,
    {
        let job = self.job;
        let period = job.cadence.period();
        let now = self.clock.now();
        // Sleeping is monotonic, so the wall clock can read just before the mark that
        // ran; scheduling from that mark keeps it from running twice. A clock a whole
        // period or more behind it was set back, and the schedule follows the clock.
        let after = match self.last_mark {
            Some(last_mark) if last_mark > now && delay_until(now, last_mark) < period => last_mark,
            Some(_) | None => now,
        };
        let mark = match job.cadence.next_mark(after) {
            Ok(mark) => mark,
            Err(error) => {
                error!(task_name = job.name, error = ?error, "Could not calculate next scheduled time");
                self.clock.sleep(period.min(MARK_RETRY_DELAY)).await;
                return Tick::MarkUnavailable;
            }
        };
        let delay = delay_until(now, mark);
        if self.last_mark.is_none() {
            info!(
                task_name = job.name,
                initial_run_time = %mark,
                delay = ?delay,
                delay_human = %format_duration(delay),
                "Scheduled task initialized"
            );
        }
        self.clock.sleep(delay).await;

        let started = tokio::time::Instant::now();
        let end = match job.limit {
            RunLimit::Cancel(limit) => match tokio::time::timeout(limit, task()).await {
                Ok(()) => RunEnd::Completed,
                Err(_) => RunEnd::TimedOut,
            },
            RunLimit::Watch(report_after) => {
                watch_run(job.name, task(), report_after).await;
                RunEnd::Completed
            }
        };
        let duration = started.elapsed();
        self.last_mark = Some(mark);
        let overran = delay_until(mark, self.clock.now()) >= period;
        match (end, overran) {
            (RunEnd::TimedOut, _) => error!(
                task_name = job.name,
                scheduled = %mark,
                duration = ?duration,
                "Scheduled task exceeded its run limit and was cancelled"
            ),
            (RunEnd::Completed, true) => warn!(
                task_name = job.name,
                scheduled = %mark,
                duration = ?duration,
                overran = true,
                "Scheduled task ran past its next mark; missed marks are skipped"
            ),
            (RunEnd::Completed, false) if completed_run_level(period) == Level::TRACE => trace!(
                task_name = job.name,
                scheduled = %mark,
                duration = ?duration,
                "Scheduled task ran"
            ),
            (RunEnd::Completed, false) => info!(
                task_name = job.name,
                scheduled = %mark,
                duration = ?duration,
                "Scheduled task ran"
            ),
        }
        Tick::Ran { mark, end, overran }
    }
}

/// Awaits `run` to completion and returns how many "still running" warnings it took.
pub(crate) async fn watch_run<Fut>(name: &'static str, run: Fut, report_after: Duration) -> u32
where
    Fut: Future<Output = ()>,
{
    let mut run = std::pin::pin!(run);
    let started = tokio::time::Instant::now();
    let mut next_report = report_after;
    let mut reports = 0_u32;
    loop {
        match tokio::time::timeout(next_report, run.as_mut()).await {
            Ok(()) => return reports,
            Err(_) => {
                reports = reports.saturating_add(1);
                warn!(
                    task_name = name,
                    running_for = ?started.elapsed(),
                    reports,
                    "Scheduled task is still running"
                );
                next_report = next_report.saturating_mul(2).min(WATCH_MAX_REPORT_INTERVAL);
            }
        }
    }
}

/// Runs `task` at every mark of `job` until the surrounding task is dropped.
pub async fn run_periodic<F, Fut>(job: PeriodicJob, task: F) -> anyhow::Result<()>
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let mut scheduler = Scheduler::new(job, WallClock);
    loop {
        scheduler.tick(&task).await;
    }
}

#[cfg(test)]
#[path = "periodic_tests.rs"]
mod tests;
