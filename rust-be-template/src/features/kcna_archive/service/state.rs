//! The service state machine and the status it reports.

use std::sync::Arc;

use kcna_archive_core::service::{archive::Archive, models::StatusResponse};

/// Public view of where the snapshot is in its life cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceState {
    /// No snapshot exists on this machine; normal where the corpus is absent.
    NotInstalled,
    /// The first load is running.
    Loading,
    /// A snapshot is in memory and answering.
    Ready,
    /// The first load failed; a reload may repair it.
    Failed,
}

/// Where a reload stands while a snapshot is serving.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Reload {
    /// None has run since this snapshot was loaded.
    Idle,
    /// One is reading the directory; this snapshot keeps answering meanwhile.
    Running,
    /// The newest one failed and left this snapshot in place.
    Failed,
}

/// Result of one attempt to read the snapshot directory.
pub(super) enum LoadOutcome {
    Loaded(Arc<Archive>),
    NotInstalled,
    /// The failure was logged where it happened.
    Failed,
}

/// How a finished load left the service.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Settled {
    /// A snapshot was read and is serving.
    Installed,
    /// There is no snapshot on disk and none in memory.
    NotInstalled,
    /// The load failed and there is no snapshot in memory.
    Failed,
    /// The load produced no snapshot and the previous one keeps serving;
    /// `missing` says the directory no longer holds one.
    KeptPrevious { missing: bool },
}

/// What the service holds, which is also the whole load life cycle. At most
/// one load runs at a time, and the two variants that say so are the only
/// record of it: there is no separate flag or lock to disagree with them.
#[derive(Clone)]
pub(super) enum Slot {
    NotInstalled,
    /// A load is running with nothing to serve meanwhile: the first load, or
    /// a reload from `NotInstalled` or `Failed`.
    Loading,
    /// The last load failed and nothing is serving.
    Failed,
    /// A snapshot is serving. A reload keeps it here until the new one
    /// replaces it, so readers never see a gap.
    Ready {
        archive: Arc<Archive>,
        reload: Reload,
    },
}

impl Slot {
    pub(super) fn state(&self) -> ServiceState {
        match self {
            Self::NotInstalled => ServiceState::NotInstalled,
            Self::Loading => ServiceState::Loading,
            Self::Ready { .. } => ServiceState::Ready,
            Self::Failed => ServiceState::Failed,
        }
    }

    /// Claims the single load. Returns `false` and changes nothing when one
    /// is already running. Starting a reload forgets an earlier failed one:
    /// what it reports is the reload in progress.
    pub(super) fn begin_load(&mut self) -> bool {
        match self {
            Self::Loading
            | Self::Ready {
                reload: Reload::Running,
                ..
            } => false,
            Self::NotInstalled | Self::Failed => {
                *self = Self::Loading;
                true
            }
            Self::Ready {
                reload: reload @ (Reload::Idle | Reload::Failed),
                ..
            } => {
                *reload = Reload::Running;
                true
            }
        }
    }

    /// Applies the outcome of the load in progress.
    pub(super) fn finish_load(&mut self, outcome: LoadOutcome) -> Settled {
        match outcome {
            LoadOutcome::Loaded(archive) => {
                *self = Self::Ready {
                    archive,
                    reload: Reload::Idle,
                };
                Settled::Installed
            }
            LoadOutcome::NotInstalled => self.finish_without_snapshot(true),
            LoadOutcome::Failed => self.finish_without_snapshot(false),
        }
    }

    /// A load that read nothing: a serving snapshot stays and remembers the
    /// failure; otherwise the slot says why there is none.
    fn finish_without_snapshot(&mut self, missing: bool) -> Settled {
        match self {
            Self::Ready { reload, .. } => {
                *reload = Reload::Failed;
                Settled::KeptPrevious { missing }
            }
            Self::NotInstalled | Self::Loading | Self::Failed if missing => {
                *self = Self::NotInstalled;
                Settled::NotInstalled
            }
            Self::NotInstalled | Self::Loading | Self::Failed => {
                *self = Self::Failed;
                Settled::Failed
            }
        }
    }

    /// Ends a load that will never report, because its task unwound or was
    /// cancelled, as a failed one.
    pub(super) fn abandon_load(&mut self) {
        match self {
            Self::Loading => *self = Self::Failed,
            Self::Ready {
                reload: reload @ Reload::Running,
                ..
            } => *reload = Reload::Failed,
            Self::NotInstalled
            | Self::Failed
            | Self::Ready {
                reload: Reload::Idle | Reload::Failed,
                ..
            } => {}
        }
    }
}

/// Service state plus, when a snapshot is loaded, its corpus summary.
#[derive(Clone, Debug)]
pub struct ArchiveStatus {
    pub state: ServiceState,
    /// A reload is running while the previous snapshot keeps serving.
    pub reloading: bool,
    /// The newest reload failed and the previous snapshot is still serving.
    /// False again as soon as another reload starts.
    pub last_reload_failed: bool,
    pub snapshot: Option<StatusResponse>,
}
