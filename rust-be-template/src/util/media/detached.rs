//! Media writes that must outlive the request that started them.
//!
//! An upload puts objects in the public bucket and then commits their
//! metadata; the compensation that deletes those objects after a failed
//! commit runs in the same future. Axum drops a handler's future when the
//! client disconnects or the request deadline passes. Dropped between the
//! first upload and the commit, that future would lose a write the client may
//! already have finished sending, and its objects would stay public until the
//! cleanup job deletes them through their pending-upload rows a day later.
//!
//! Shutdown is the same hazard at process scale: stopping the runtime drops
//! every task. The writes are therefore counted, and the last shutdown hook
//! waits for the count to reach zero within its share of the hook budget.

use std::{
    future::Future,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicUsize, Ordering},
    },
};

use tokio::{sync::Notify, task::JoinError};

/// The process's detached writes. One counter for the whole process: shutdown
/// has to wait for every feature's writes, not one feature's.
static DETACHED_WRITES: LazyLock<Arc<DetachedWrites>> =
    LazyLock::new(|| Arc::new(DetachedWrites::new()));

/// Runs `work` on its own task and waits for it.
///
/// Dropping the returned future cancels only the wait. The task still runs
/// the write through to its commit or its compensation, bounded by the
/// object-store and database timeouts rather than by the request deadline,
/// and shutdown waits for it through [`detached_writes_finished`].
pub async fn run_detached<T, F>(work: F) -> Result<T, JoinError>
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    DETACHED_WRITES.run(work).await
}

/// Resolves once no detached write is running. Writes started meanwhile are
/// waited for too, so the caller bounds the wait.
pub async fn detached_writes_finished() {
    DETACHED_WRITES.idle().await;
}

/// Counts writes from the moment they are spawned until their task ends.
pub(crate) struct DetachedWrites {
    running: AtomicUsize,
    finished: Notify,
}

impl DetachedWrites {
    pub(crate) fn new() -> Self {
        Self {
            running: AtomicUsize::new(0),
            finished: Notify::new(),
        }
    }

    pub(crate) async fn run<T, F>(self: &Arc<Self>, work: F) -> Result<T, JoinError>
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        // Counted before the task exists, so `idle` cannot observe zero between
        // the spawn and the task's first poll. The guard moves into the task and
        // is dropped when the write ends, panics, or is dropped with the runtime.
        let running = Running::enter(Arc::clone(self));
        tokio::spawn(async move {
            let _running = running;
            work.await
        })
        .await
    }

    pub(crate) async fn idle(&self) {
        loop {
            let finished = self.finished.notified();
            tokio::pin!(finished);
            // Registered before the count is read, so a write ending between the
            // read and the wait still wakes this waiter.
            finished.as_mut().enable();
            if self.running.load(Ordering::SeqCst) == 0 {
                return;
            }
            finished.await;
        }
    }
}

/// One running write; dropping it ends the count for that write.
struct Running(Arc<DetachedWrites>);

impl Running {
    fn enter(writes: Arc<DetachedWrites>) -> Self {
        writes.running.fetch_add(1, Ordering::SeqCst);
        Self(writes)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.0.running.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0.finished.notify_waiters();
        }
    }
}

#[cfg(test)]
#[path = "detached_tests.rs"]
mod tests;
