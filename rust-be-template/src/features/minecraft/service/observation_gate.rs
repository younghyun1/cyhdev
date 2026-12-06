//! The single reservation that keeps backend requests from overlapping inside Paper.
//!
//! The plugin serves one world request at a time and cannot see its caller disconnect,
//! so every operation that makes it work holds this gate for its whole exchange. The
//! gate is a small state machine: `Idle` or an expired phase becomes `Reserved` when an
//! operation begins, `Reserved` becomes `CoolingDown` when the operation reports its end,
//! and a reservation dropped without that report stays `Reserved` until the operation's
//! own deadline has passed, because Paper may still be finishing the work.

use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{Mutex, OwnedMutexGuard},
    time::Instant,
};

/// Pause after every finished operation, so one client cannot keep Paper continuously busy.
pub(super) const COOLDOWN: Duration = Duration::from_secs(1);

/// Slack between an operation's deadline and the release of a reservation that never
/// reported its end; it matches the cooldown a reported end would have added.
const RELEASE_MARGIN: Duration = COOLDOWN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// No operation has run yet, or the test fixture cleared the previous one.
    Idle,
    /// The last operation reported its end; new work may begin at `until`.
    CoolingDown { until: Instant },
    /// An operation is running, or ended without reporting; the slot frees at `until`.
    Reserved { until: Instant },
}

impl Phase {
    /// The instant before which no new operation may begin, when that is still ahead.
    fn blocked_until(self, now: Instant) -> Option<Instant> {
        match self {
            Self::Idle => None,
            Self::CoolingDown { until } | Self::Reserved { until } => {
                if until > now {
                    Some(until)
                } else {
                    None
                }
            }
        }
    }
}

/// The slot is held, cooling down, or could not be obtained within the allowed wait.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Minecraft observation slot is busy")]
pub(super) struct Busy;

/// Exclusive right to run one operation; give it back with [`Reservation::finish`].
pub(super) struct Reservation {
    phase: OwnedMutexGuard<Phase>,
}

impl Reservation {
    /// Record that Paper answered or the deadline fired, and start the cooldown.
    pub(super) fn finish(mut self, cooldown: Duration) {
        *self.phase = Phase::CoolingDown {
            until: Instant::now() + cooldown,
        };
    }
}

pub(super) struct ObservationGate {
    // The lock is held for the whole operation, so a held lock means "running" and the
    // stored phase only matters once it is released.
    phase: Arc<Mutex<Phase>>,
}

impl ObservationGate {
    pub(super) fn new() -> Self {
        Self {
            phase: Arc::new(Mutex::new(Phase::Idle)),
        }
    }

    /// Public paths never wait: a browser retry is cheaper than a server-side queue.
    pub(super) fn try_begin(&self, deadline: Duration) -> Result<Reservation, Busy> {
        let mut phase = match Arc::clone(&self.phase).try_lock_owned() {
            Ok(phase) => phase,
            Err(_) => return Err(Busy),
        };
        let now = Instant::now();
        if phase.blocked_until(now).is_some() {
            return Err(Busy);
        }
        *phase = Phase::Reserved {
            until: now + deadline + RELEASE_MARGIN,
        };
        Ok(Reservation { phase })
    }

    /// Wait at most `wait` for a running operation and its cooldown, then reserve.
    ///
    /// Only callers that are already coalesced to one task may use this, otherwise the
    /// lock's waiters would form the queue that `try_begin` exists to prevent. The lock
    /// is fair, so a waiter is served before public callers that arrive after it.
    pub(super) async fn begin_within(
        &self,
        wait: Duration,
        deadline: Duration,
    ) -> Result<Reservation, Busy> {
        let give_up = Instant::now() + wait;
        let lock = Arc::clone(&self.phase).lock_owned();
        let mut phase = match tokio::time::timeout_at(give_up, lock).await {
            Ok(phase) => phase,
            Err(_) => return Err(Busy),
        };
        if let Some(until) = phase.blocked_until(Instant::now()) {
            // An unreported reservation can outlast the bound; do not sleep past it.
            if until > give_up {
                return Err(Busy);
            }
            // Sleeping with the lock held keeps this caller's place in line.
            tokio::time::sleep_until(until).await;
        }
        *phase = Phase::Reserved {
            until: Instant::now() + deadline + RELEASE_MARGIN,
        };
        Ok(Reservation { phase })
    }

    /// The stored phase, or `None` while an operation holds the gate.
    #[cfg(test)]
    pub(super) fn phase(&self) -> Option<Phase> {
        match self.phase.try_lock() {
            Ok(phase) => Some(*phase),
            Err(_) => None,
        }
    }

    /// Replace the stored phase once any running operation has released the gate.
    #[cfg(test)]
    pub(super) async fn set_phase(&self, phase: Phase) {
        *self.phase.lock().await = phase;
    }
}

#[cfg(test)]
#[path = "observation_gate_tests.rs"]
mod tests;
