//! Snapshot loading: the first load at startup and atomic reloads.

use std::{sync::Arc, time::Instant};

use kcna_archive_core::snapshot::layout::manifest_path;
use tracing::{error, info, warn};

use super::{
    archive_service::KcnaArchiveService,
    state::{LoadOutcome, Settled},
};
use crate::features::kcna_archive::error::{ArchiveError, UnavailableReason};

/// The one load in progress, from the moment the slot was claimed for it.
///
/// Dropped before it settled, which happens when its task unwinds or is
/// cancelled, it ends the load as failed. Otherwise the slot would go on
/// saying that a load is running and every later reload would be refused as
/// a conflict.
pub(super) struct LoadClaim {
    service: KcnaArchiveService,
    settled: bool,
}

impl LoadClaim {
    /// Claims the load, or returns `None` when one is already running. The
    /// check and the claim are one critical section, so of two concurrent
    /// requests exactly one loads, and nothing that only reads the state can
    /// make a request look like the second.
    fn begin(service: &KcnaArchiveService) -> Option<Self> {
        let claimed = service.inner.slot_mut().begin_load();
        claimed.then(|| Self {
            service: service.clone(),
            settled: false,
        })
    }

    /// The claim a new service starts with: its slot is created loading.
    pub(super) fn initial(service: &KcnaArchiveService) -> Self {
        Self {
            service: service.clone(),
            settled: false,
        }
    }

    /// Reads the directory and applies the outcome.
    async fn run(mut self) -> Settled {
        let outcome = self.service.load_snapshot().await;
        let settled = self.service.inner.slot_mut().finish_load(outcome);
        self.settled = true;
        settled
    }

    /// The startup load; nobody waits for its result.
    pub(super) async fn run_first(self) {
        let directory = self.service.inner.directory.clone();
        if self.run().await == Settled::NotInstalled {
            // The normal state on machines without the corpus: one line.
            info!(
                directory = %directory.display(),
                "KCNA archive snapshot is not installed; archive routes report it unavailable"
            );
        }
    }
}

impl Drop for LoadClaim {
    fn drop(&mut self) {
        if !self.settled {
            self.service.inner.slot_mut().abandon_load();
        }
    }
}

impl KcnaArchiveService {
    /// Reads the snapshot from disk again and swaps it in atomically.
    ///
    /// The previous snapshot keeps serving until the new one is ready, and a
    /// failed reload keeps it. Only one load runs at a time; a second request
    /// gets [`ArchiveError::Busy`]. The work runs on a detached task, so a
    /// client that disconnects drops this future and not the load.
    pub async fn reload(&self) -> Result<(), ArchiveError> {
        let Some(claim) = LoadClaim::begin(self) else {
            return Err(ArchiveError::Busy);
        };
        let settled = match tokio::spawn(claim.run()).await {
            Ok(settled) => settled,
            Err(source) => {
                error!(error = %source, "KCNA archive reload task did not finish");
                return Err(ArchiveError::Internal);
            }
        };
        match settled {
            Settled::Installed => Ok(()),
            Settled::NotInstalled => {
                Err(ArchiveError::Unavailable(UnavailableReason::NotInstalled))
            }
            Settled::Failed => Err(ArchiveError::ReloadFailed),
            Settled::KeptPrevious { missing } => {
                if missing {
                    warn!(
                        directory = %self.inner.directory.display(),
                        "KCNA archive snapshot disappeared from disk; the loaded one keeps serving"
                    );
                }
                Err(ArchiveError::ReloadFailed)
            }
        }
    }

    /// Checks for the snapshot and reads it on the blocking pool. Failures are
    /// logged here, once, with structured fields.
    async fn load_snapshot(&self) -> LoadOutcome {
        let directory = self.inner.directory.clone();
        let manifest = manifest_path(&directory);
        match tokio::fs::try_exists(&manifest).await {
            Ok(true) => {}
            Ok(false) => return LoadOutcome::NotInstalled,
            Err(source) => {
                error!(
                    path = %manifest.display(),
                    error = %source,
                    "KCNA archive snapshot manifest could not be checked"
                );
                return LoadOutcome::Failed;
            }
        }
        let loader = Arc::clone(&self.inner.loader);
        let started = Instant::now();
        let path = directory.clone();
        match tokio::task::spawn_blocking(move || loader(&path)).await {
            Ok(Ok(archive)) => {
                info!(
                    directory = %directory.display(),
                    memory_bytes = archive.memory_bytes(),
                    elapsed = ?started.elapsed(),
                    "KCNA archive snapshot loaded into memory"
                );
                LoadOutcome::Loaded(Arc::new(archive))
            }
            Ok(Err(source)) => {
                error!(
                    directory = %directory.display(),
                    error = %source,
                    "KCNA archive snapshot failed to load"
                );
                LoadOutcome::Failed
            }
            Err(source) => {
                error!(
                    directory = %directory.display(),
                    error = %source,
                    "KCNA archive load task did not finish"
                );
                LoadOutcome::Failed
            }
        }
    }
}
