use std::{
    collections::VecDeque,
    error::Error,
    future::Future,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use jiff::{SignedDuration, Timestamp};

use tracing::Level;

use super::{
    Cadence, PeriodicJob, RunEnd, RunLimit, Scheduler, SchedulerClock, Tick, completed_run_level,
    watch_run,
};

type TestResult = Result<(), Box<dyn Error>>;

const EVERY_MINUTE: Cadence = Cadence::EveryMinute {
    second: 0,
    millisecond: 0,
};

/// A clock that only moves when the scheduler sleeps or a test job "works".
struct TestClock {
    now: Mutex<Timestamp>,
    /// How far the wall clock trails the end of each sleep.
    sleep_shortfall: Duration,
}

impl TestClock {
    fn starting_at(text: &str, sleep_shortfall: Duration) -> Result<Arc<Self>, Box<dyn Error>> {
        Ok(Arc::new(Self {
            now: Mutex::new(text.parse::<Timestamp>()?),
            sleep_shortfall,
        }))
    }

    fn reading(&self) -> MutexGuard<'_, Timestamp> {
        match self.now.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn set(&self, text: &str) -> Result<(), Box<dyn Error>> {
        *self.reading() = text.parse::<Timestamp>()?;
        Ok(())
    }

    fn advance(&self, by: Duration) {
        let mut now = self.reading();
        if let Ok(by) = SignedDuration::try_from(by) {
            *now += by;
        }
    }
}

impl SchedulerClock for Arc<TestClock> {
    fn now(&self) -> Timestamp {
        *self.reading()
    }

    fn sleep(&self, delay: Duration) -> impl Future<Output = ()> + Send {
        self.advance(delay.saturating_sub(self.sleep_shortfall));
        std::future::ready(())
    }
}

fn job(limit: RunLimit) -> PeriodicJob {
    PeriodicJob {
        name: "TEST_JOB",
        cadence: EVERY_MINUTE,
        limit,
    }
}

fn ran(mark: &str, end: RunEnd, overran: bool) -> Result<Tick, Box<dyn Error>> {
    Ok(Tick::Ran {
        mark: mark.parse::<Timestamp>()?,
        end,
        overran,
    })
}

#[tokio::test]
async fn an_overrun_skips_the_missed_mark_and_later_runs_stay_on_schedule() -> TestResult {
    let clock = TestClock::starting_at("2026-03-01T12:00:10Z", Duration::ZERO)?;
    let mut scheduler = Scheduler::new(
        job(RunLimit::Watch(Duration::from_secs(60))),
        Arc::clone(&clock),
    );
    // Seconds each run "takes"; the first outlasts the one-minute period.
    let run_seconds = Mutex::new(VecDeque::from([70_u64, 1, 1, 1]));
    let work_clock = Arc::clone(&clock);
    let task = move || {
        let seconds = match run_seconds.lock() {
            Ok(mut queue) => queue.pop_front().unwrap_or(0),
            Err(_) => 0,
        };
        work_clock.advance(Duration::from_secs(seconds));
        std::future::ready(())
    };

    let mut ticks = Vec::new();
    for _ in 0..4 {
        ticks.push(scheduler.tick(&task).await);
    }

    assert_eq!(
        ticks,
        vec![
            ran("2026-03-01T12:01:00Z", RunEnd::Completed, true)?,
            // 12:02 came due during the first run and is skipped, not run late.
            ran("2026-03-01T12:03:00Z", RunEnd::Completed, false)?,
            ran("2026-03-01T12:04:00Z", RunEnd::Completed, false)?,
            ran("2026-03-01T12:05:00Z", RunEnd::Completed, false)?,
        ]
    );
    Ok(())
}

#[tokio::test]
async fn a_wall_clock_that_trails_the_sleep_never_repeats_a_mark() -> TestResult {
    let clock = TestClock::starting_at("2026-03-01T12:00:10Z", Duration::from_millis(5))?;
    let mut scheduler = Scheduler::new(
        job(RunLimit::Watch(Duration::from_secs(60))),
        Arc::clone(&clock),
    );
    let task = || std::future::ready(());

    let mut ticks = Vec::new();
    for _ in 0..3 {
        ticks.push(scheduler.tick(&task).await);
    }

    // After each sleep the clock reads 5 ms before the mark that just ran.
    assert_eq!(
        ticks,
        vec![
            ran("2026-03-01T12:01:00Z", RunEnd::Completed, false)?,
            ran("2026-03-01T12:02:00Z", RunEnd::Completed, false)?,
            ran("2026-03-01T12:03:00Z", RunEnd::Completed, false)?,
        ]
    );
    Ok(())
}

#[tokio::test]
async fn a_clock_set_back_by_more_than_a_period_is_followed() -> TestResult {
    let clock = TestClock::starting_at("2026-03-01T12:00:10Z", Duration::ZERO)?;
    let mut scheduler = Scheduler::new(
        job(RunLimit::Watch(Duration::from_secs(60))),
        Arc::clone(&clock),
    );
    let task = || std::future::ready(());

    let first = scheduler.tick(&task).await;
    clock.set("2026-03-01T11:00:30Z")?;
    let second = scheduler.tick(&task).await;
    let third = scheduler.tick(&task).await;

    assert_eq!(
        first,
        ran("2026-03-01T12:01:00Z", RunEnd::Completed, false)?
    );
    // Waiting for 12:02 would stop the job for an hour.
    assert_eq!(
        second,
        ran("2026-03-01T11:01:00Z", RunEnd::Completed, false)?
    );
    assert_eq!(
        third,
        ran("2026-03-01T11:02:00Z", RunEnd::Completed, false)?
    );
    Ok(())
}

#[tokio::test]
async fn a_run_that_never_finishes_is_cut_at_its_limit_and_the_next_mark_runs() -> TestResult {
    let clock = TestClock::starting_at("2026-03-01T12:00:10Z", Duration::ZERO)?;
    let limit = Duration::from_millis(30);
    let mut scheduler = Scheduler::new(job(RunLimit::Cancel(limit)), Arc::clone(&clock));
    let calls = Arc::new(AtomicUsize::new(0));
    let task_calls = Arc::clone(&calls);
    let task = move || {
        let stuck = task_calls.fetch_add(1, Ordering::AcqRel) == 0;
        async move {
            if stuck {
                std::future::pending::<()>().await;
            }
        }
    };

    let started = tokio::time::Instant::now();
    let first = scheduler.tick(&task).await;
    assert!(started.elapsed() >= limit);
    let second = scheduler.tick(&task).await;

    assert_eq!(first, ran("2026-03-01T12:01:00Z", RunEnd::TimedOut, false)?);
    assert_eq!(
        second,
        ran("2026-03-01T12:02:00Z", RunEnd::Completed, false)?
    );
    assert_eq!(calls.load(Ordering::Acquire), 2);
    Ok(())
}

#[tokio::test]
async fn a_watched_run_is_reported_but_never_cancelled() {
    let finished = Arc::new(AtomicUsize::new(0));
    let run_finished = Arc::clone(&finished);
    let reports = watch_run(
        "TEST_JOB",
        async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            run_finished.fetch_add(1, Ordering::AcqRel);
        },
        Duration::from_millis(10),
    )
    .await;
    assert_eq!(finished.load(Ordering::Acquire), 1);
    // Reports are due at 10, 30, and 70 ms; a loaded machine may merge some of them.
    assert!((1..=3).contains(&reports), "{reports} reports");
}

#[test]
fn consecutive_marks_of_every_cadence_are_one_period_apart() -> TestResult {
    let start = "2026-03-01T12:34:56.789Z".parse::<Timestamp>()?;
    for cadence in [
        Cadence::EverySecond {
            millisecond: 500,
            microsecond: 0,
        },
        Cadence::EveryMinute {
            second: 20,
            millisecond: 0,
        },
        Cadence::EveryHour {
            minute: 45,
            second: 0,
        },
        Cadence::EveryDay {
            hour: 6,
            minute: 30,
            second: 0,
        },
    ] {
        let first = cadence.next_mark(start)?;
        let second = cadence.next_mark(first)?;
        assert!(first > start, "{cadence:?}");
        assert_eq!(
            Duration::try_from(second.duration_since(first))?,
            cadence.period(),
            "{cadence:?}"
        );
    }
    Ok(())
}

#[test]
fn only_jobs_of_a_minute_or_longer_record_each_run_above_trace() {
    let every_second = Cadence::EverySecond {
        millisecond: 0,
        microsecond: 0,
    };
    assert_eq!(completed_run_level(every_second.period()), Level::TRACE);
    assert_eq!(completed_run_level(EVERY_MINUTE.period()), Level::INFO);
}
