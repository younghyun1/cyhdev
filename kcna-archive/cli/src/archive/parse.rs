//! Page parsing off the collection task.
//!
//! Every collector future of a run is polled by one task, so a page parsed
//! inline holds up request dispatch and every other page of both sources for
//! as long as it takes. Parsing runs on the blocking pool instead, a bounded
//! number of pages at a time.

use std::sync::Arc;

use tokio::sync::Semaphore;

use crate::{
    error::{Error, Result},
    importer::common::parse_parallelism,
};

/// Runs CPU-bound page work on the blocking pool, one page per permit, so the
/// raw pages being parsed at once stay bounded by the core count.
pub(crate) struct Parser {
    permits: Arc<Semaphore>,
}

impl Parser {
    pub(crate) fn new() -> Self {
        Self {
            permits: Arc::new(Semaphore::new(parse_parallelism())),
        }
    }

    /// Runs `work` on the blocking pool and returns what it produced.
    ///
    /// The closure owns everything it reads and shares nothing with the
    /// collectors: storing a page and recording it stay on the caller's side,
    /// after this returns. A run interrupted meanwhile therefore only drops
    /// a result; a closure that already started finishes on its own thread
    /// and holds no lock that the final manifest flush waits for.
    pub(crate) async fn run<T, F>(&self, work: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let permit = match Arc::clone(&self.permits).acquire_owned().await {
            Ok(permit) => permit,
            // The semaphore is never closed; this is reported, not assumed.
            Err(_) => {
                return Err(Error::InvalidRecord(
                    "page parser is no longer accepting work".to_owned(),
                ));
            }
        };
        let parsed = tokio::task::spawn_blocking(move || {
            let parsed = work();
            drop(permit);
            parsed
        })
        .await?;
        Ok(parsed)
    }
}
