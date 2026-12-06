//! The periodic maintenance jobs: their schedules, run limits, and registration.

use std::{future::Future, sync::Arc, time::Duration};

use tracing::info;

use super::{
    periodic::{Cadence, PeriodicJob, RunLimit, run_periodic},
    supervisor::supervise,
};
use crate::{
    features::accounts::domain::retention_notifications::RETENTION_NOTIFICATION_CLAIM_MINUTES,
    init::state::ServerState,
    jobs::{
        auth::{
            invalidate_sessions::invalidate_sessions, update_system_stats::update_system_stats,
        },
        maintenance::{
            compress_logs::compress_old_logs, flush_blog_views::flush_blog_views,
            flush_photograph_views::flush_photograph_views, flush_visitor_logs::flush_visitor_logs,
            prune_auth_abuse::prune_auth_abuse,
            prune_forum_notifications::prune_forum_notifications,
            prune_live_chat::prune_live_chat_rate_windows, prune_live_chat::prune_live_chat_state,
            prune_photograph_batches::prune_photograph_batches,
            refresh_oidc_keys::refresh_oidc_keys, retry_media_cleanup::retry_media_object_cleanup,
            send_retention_notifications::send_retention_notifications,
        },
    },
};

/// Jobs that wait only on memory, local files, or the database are never cancelled:
/// several settle buffers or counters after an await, so dropping one mid-run would
/// lose or double count work, and the pool checkout and statement timeouts already
/// bound their database waits. A run still going after a minute is reported.
const LOCAL_JOB: RunLimit = RunLimit::Watch(Duration::from_secs(60));
/// Compressing a large day of logs legitimately takes minutes.
const LOG_COMPRESSION: RunLimit = RunLimit::Watch(Duration::from_secs(30 * 60));
/// Object deletes are cut at 30 seconds each and run four at a time over at most 32
/// candidates. A dropped pass leaves its ledger rows for the next one; deleting an
/// object again is harmless.
const MEDIA_CLEANUP: RunLimit = RunLimit::Cancel(Duration::from_secs(6 * 60));
/// Each provider request already times out after ten seconds.
const OIDC_KEY_REFRESH: RunLimit = RunLimit::Cancel(Duration::from_secs(2 * 60));
/// A delivery batch holds its rows by a claim of this length. Past it the batch is
/// reclaimed by the next run anyway, so waiting longer only delays that run.
const RETENTION_NOTIFICATIONS: RunLimit = RunLimit::Cancel(Duration::from_secs(
    60 * RETENTION_NOTIFICATION_CLAIM_MINUTES.unsigned_abs(),
));

/// Starts one supervised job that calls `task` with the shared state at every mark.
fn spawn_job<F, Fut>(
    state: &Arc<ServerState>,
    name: &'static str,
    cadence: Cadence,
    limit: RunLimit,
    task: F,
) where
    F: Fn(Arc<ServerState>) -> Fut + Copy + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let state = Arc::clone(state);
    let job = PeriodicJob {
        name,
        cadence,
        limit,
    };
    supervise(name, move || {
        let state = Arc::clone(&state);
        run_periodic(job, move || task(Arc::clone(&state)))
    });
}

const fn every_second(millisecond: u32) -> Cadence {
    Cadence::EverySecond {
        millisecond,
        microsecond: 0,
    }
}

const fn every_minute(second: u32) -> Cadence {
    Cadence::EveryMinute {
        second,
        millisecond: 0,
    }
}

const fn every_hour(minute: u32) -> Cadence {
    Cadence::EveryHour { minute, second: 0 }
}

pub async fn task_init(state: Arc<ServerState>) -> anyhow::Result<()> {
    info!("Task scheduler running...");

    // Startup sweep: batch staging directories from earlier processes are
    // orphaned because the in-memory tracker starts empty; ones this process
    // creates carry its token and are kept.
    tokio::spawn(async {
        match crate::util::image::batch_pipeline::sweep_stale_batch_dirs().await {
            Ok(removed) if removed > 0 => {
                info!(
                    removed,
                    "Removed stale photograph batch staging directories"
                )
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(%error, "Failed startup sweep of batch staging directories")
            }
        }
    });

    let state = &state;
    // Offsets within the second, minute, and hour stagger the jobs.
    spawn_job(
        state,
        "INVALIDATE_EXPIRED_SESSIONS",
        every_hour(30),
        LOCAL_JOB,
        invalidate_sessions,
    );
    spawn_job(
        state,
        "UPDATE_SYSTEM_STATS",
        every_second(0),
        LOCAL_JOB,
        update_system_stats,
    );
    let daily_at_0630 = Cadence::EveryDay {
        hour: 6,
        minute: 30,
        second: 0,
    };
    spawn_job(
        state,
        "COMPRESS_OLD_LOGS",
        daily_at_0630,
        LOG_COMPRESSION,
        compress_old_logs,
    );
    spawn_job(
        state,
        "FLUSH_VISITOR_LOGS",
        every_minute(0),
        LOCAL_JOB,
        flush_visitor_logs,
    );
    spawn_job(
        state,
        "PRUNE_AUTH_ABUSE",
        every_minute(10),
        LOCAL_JOB,
        prune_auth_abuse,
    );
    spawn_job(
        state,
        "REFRESH_OIDC_KEYS",
        every_hour(45),
        OIDC_KEY_REFRESH,
        refresh_oidc_keys,
    );
    spawn_job(
        state,
        "PRUNE_LIVE_CHAT_STATE",
        every_minute(30),
        LOCAL_JOB,
        prune_live_chat_state,
    );
    spawn_job(
        state,
        "PRUNE_LIVE_CHAT_RATE_WINDOWS",
        every_second(500),
        LOCAL_JOB,
        prune_live_chat_rate_windows,
    );
    spawn_job(
        state,
        "FLUSH_PHOTOGRAPH_VIEWS",
        every_minute(15),
        LOCAL_JOB,
        flush_photograph_views,
    );
    spawn_job(
        state,
        "FLUSH_BLOG_VIEWS",
        every_minute(45),
        LOCAL_JOB,
        flush_blog_views,
    );
    spawn_job(
        state,
        "PRUNE_PHOTOGRAPH_BATCHES",
        every_minute(45),
        LOCAL_JOB,
        prune_photograph_batches,
    );
    spawn_job(
        state,
        "RETRY_MEDIA_OBJECT_CLEANUP",
        every_minute(20),
        MEDIA_CLEANUP,
        |state: Arc<ServerState>| retry_media_object_cleanup(state.account_service()),
    );
    spawn_job(
        state,
        "SEND_RETENTION_NOTIFICATIONS",
        every_minute(40),
        RETENTION_NOTIFICATIONS,
        send_retention_notifications,
    );
    spawn_job(
        state,
        "PRUNE_FORUM_NOTIFICATIONS",
        every_hour(50),
        LOCAL_JOB,
        prune_forum_notifications,
    );

    Ok(())
}
