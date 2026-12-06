//! Clonable handle owning the snapshot state of the archive.
//!
//! The service keeps one snapshot in memory behind a short-lived lock. Queries
//! clone the `Arc` out of the lock and run on the blocking pool under a small
//! semaphore, so a reload replaces the snapshot atomically while queries that
//! already started finish on the old one. Peak memory during a reload is
//! therefore about two snapshots.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard},
};

use kcna_archive_core::{
    error::Error as CoreError,
    service::archive::{Archive, ServiceError},
};
use tokio::sync::Semaphore;
use tracing::error;

use super::{
    access::{AccessPolicy, ReaderStore},
    config::KcnaArchiveConfig,
    loading::LoadClaim,
    state::{ArchiveStatus, Reload, Slot},
};
use crate::features::kcna_archive::error::{ArchiveError, UnavailableReason};

/// Archive queries that may run on the blocking pool at once. Each one is
/// CPU-bound for a few milliseconds, so this is well above what the listed
/// readers produce and they do not queue behind one another. It still bounds
/// a runaway burst, which would otherwise take every thread of the blocking
/// pool shared with image processing and password hashing.
pub const MAX_CONCURRENT_QUERIES: usize = 64;

/// Reads a snapshot directory into memory. Production uses
/// `Archive::load_into_memory`; tests substitute a gated loader.
pub type SnapshotLoader = Arc<dyn Fn(&Path) -> Result<Archive, CoreError> + Send + Sync>;

/// State shared by every clone of the handle.
pub(super) struct Inner {
    pub(super) directory: PathBuf,
    pub(super) loader: SnapshotLoader,
    /// The snapshot and the load life cycle. A standard lock, not an async
    /// one: every critical section is a read or an assignment with no await
    /// inside, and the claim that ends an abandoned load takes it while it is
    /// being dropped.
    slot: RwLock<Slot>,
    pub(super) queries: Arc<Semaphore>,
    /// Who may read the archive; see the `access` module.
    pub(super) access: AccessPolicy,
}

impl Inner {
    /// The slot for reading. No critical section can panic, so a poisoned
    /// lock still guards a consistent value and is used as it is.
    pub(super) fn slot(&self) -> RwLockReadGuard<'_, Slot> {
        match self.slot.read() {
            Ok(slot) => slot,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// The slot for a state transition; see [`Inner::slot`] on poisoning.
    pub(super) fn slot_mut(&self) -> RwLockWriteGuard<'_, Slot> {
        match self.slot.write() {
            Ok(slot) => slot,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// Handle to the in-memory archive; cloning shares the same state.
#[derive(Clone)]
pub struct KcnaArchiveService {
    pub(super) inner: Arc<Inner>,
}

impl KcnaArchiveService {
    /// Starts the service from `KCNA_ARCHIVE_DIR` and returns at once; the
    /// snapshot loads on the blocking pool while the server accepts requests.
    pub async fn start_from_environment(store: Arc<dyn ReaderStore>) -> Self {
        let config = KcnaArchiveConfig::from_environment();
        Self::start_with_store(config.directory, Arc::new(Archive::load_into_memory), store).await
    }

    /// Starts the service on `directory` with an empty reader store in memory.
    #[cfg(test)]
    pub(crate) async fn start(directory: PathBuf, loader: SnapshotLoader) -> Self {
        let store = Arc::new(super::test_store::MemoryReaderStore::default());
        Self::start_with_store(directory, loader, store).await
    }

    /// Starts the service on `directory` with an explicit loader and store.
    pub(crate) async fn start_with_store(
        directory: PathBuf,
        loader: SnapshotLoader,
        store: Arc<dyn ReaderStore>,
    ) -> Self {
        let service = Self {
            inner: Arc::new(Inner {
                directory,
                loader,
                // Born loading, so an early reload request gets a conflict.
                slot: RwLock::new(Slot::Loading),
                queries: Arc::new(Semaphore::new(MAX_CONCURRENT_QUERIES)),
                access: AccessPolicy::new(store),
            }),
        };
        let first_load = LoadClaim::initial(&service);
        // One short query; the database is already up when the service starts.
        service.load_readers().await;
        tokio::spawn(first_load.run_first());
        service
    }

    /// The service state and, when ready, the snapshot's corpus summary.
    pub async fn status(&self) -> Result<ArchiveStatus, ArchiveError> {
        // One read of the slot gives a consistent view, and reading never
        // stands in the way of a reload request.
        let slot = self.inner.slot().clone();
        let state = slot.state();
        let (reload, snapshot) = match slot {
            Slot::Ready { archive, reload } => {
                let summary = self.run(archive, |archive| archive.status()).await?;
                (reload, Some(summary))
            }
            Slot::NotInstalled | Slot::Loading | Slot::Failed => (Reload::Idle, None),
        };
        Ok(ArchiveStatus {
            state,
            reloading: reload == Reload::Running,
            last_reload_failed: reload == Reload::Failed,
            snapshot,
        })
    }

    /// Runs one read on the loaded snapshot, or says why there is none.
    pub(super) async fn query<T, F>(&self, operation: F) -> Result<T, ArchiveError>
    where
        T: Send + 'static,
        F: FnOnce(&Archive) -> Result<T, ServiceError> + Send + 'static,
    {
        let archive = self.ready()?;
        self.run(archive, operation).await
    }

    fn ready(&self) -> Result<Arc<Archive>, ArchiveError> {
        match &*self.inner.slot() {
            Slot::Ready { archive, .. } => Ok(Arc::clone(archive)),
            Slot::NotInstalled => Err(ArchiveError::Unavailable(UnavailableReason::NotInstalled)),
            Slot::Loading => Err(ArchiveError::Unavailable(UnavailableReason::Loading)),
            Slot::Failed => Err(ArchiveError::Unavailable(UnavailableReason::Failed)),
        }
    }

    /// Executes `operation` on the blocking pool under the query semaphore.
    /// The permit moves into the blocking task, so it is held until the work
    /// ends even when the request that asked for it is dropped.
    async fn run<T, F>(&self, archive: Arc<Archive>, operation: F) -> Result<T, ArchiveError>
    where
        T: Send + 'static,
        F: FnOnce(&Archive) -> Result<T, ServiceError> + Send + 'static,
    {
        let permit = match Arc::clone(&self.inner.queries).acquire_owned().await {
            Ok(permit) => permit,
            Err(source) => {
                error!(error = %source, "KCNA archive query semaphore is closed");
                return Err(ArchiveError::Internal);
            }
        };
        let joined = tokio::task::spawn_blocking(move || {
            let outcome = operation(&archive);
            drop(permit);
            outcome
        })
        .await;
        match joined {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(failure)) => Err(map_core_error(failure)),
            Err(source) => {
                error!(error = %source, "KCNA archive query task did not finish");
                Err(ArchiveError::Internal)
            }
        }
    }
}

/// Translates the core service's error into the feature error. An index
/// failure is logged here, where the context is known, and reported opaquely.
fn map_core_error(failure: ServiceError) -> ArchiveError {
    match failure {
        ServiceError::BadRequest => ArchiveError::BadRequest,
        ServiceError::NotFound => ArchiveError::NotFound,
        ServiceError::Unavailable(source) => {
            error!(error = %source, "KCNA archive query failed");
            ArchiveError::Internal
        }
    }
}
