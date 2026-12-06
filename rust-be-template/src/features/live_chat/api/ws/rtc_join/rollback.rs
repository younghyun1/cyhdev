//! What a failed join must undo. Kept as plain data so the order of the
//! steps is testable without building a peer connection.

/// How far a join got before it failed. Each stage adds to what must be undone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum JoinStage {
    /// A room slot is reserved; nothing else exists yet.
    SlotReserved,
    /// The peer connection holds a UDP port.
    ConnectionBuilt,
    /// The participant row is open.
    ParticipantRecorded,
}

/// One action of a join rollback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RollbackStep {
    CloseConnection,
    CloseParticipantRow,
    ReleaseSlot,
    RemoveEmptyRoom,
}

/// What a join that failed at `stage` must undo, in the order it runs.
///
/// The slot is released last among the room's resources so the room cannot be
/// collected while the join still uses it, and the empty-room check follows
/// the release because it reads the slot count.
pub(super) fn rollback_steps(stage: JoinStage) -> &'static [RollbackStep] {
    match stage {
        JoinStage::SlotReserved => &[RollbackStep::ReleaseSlot, RollbackStep::RemoveEmptyRoom],
        JoinStage::ConnectionBuilt => &[
            RollbackStep::CloseConnection,
            RollbackStep::ReleaseSlot,
            RollbackStep::RemoveEmptyRoom,
        ],
        JoinStage::ParticipantRecorded => &[
            RollbackStep::CloseConnection,
            RollbackStep::CloseParticipantRow,
            RollbackStep::ReleaseSlot,
            RollbackStep::RemoveEmptyRoom,
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn position(steps: &[RollbackStep], step: RollbackStep) -> Option<usize> {
        steps.iter().position(|candidate| *candidate == step)
    }

    #[test]
    fn a_failed_peer_connection_only_returns_the_slot() {
        assert_eq!(
            rollback_steps(JoinStage::SlotReserved),
            [RollbackStep::ReleaseSlot, RollbackStep::RemoveEmptyRoom]
        );
    }

    #[test]
    fn a_failed_participant_row_also_closes_the_connection() {
        assert_eq!(
            rollback_steps(JoinStage::ConnectionBuilt),
            [
                RollbackStep::CloseConnection,
                RollbackStep::ReleaseSlot,
                RollbackStep::RemoveEmptyRoom
            ]
        );
    }

    #[test]
    fn a_failed_negotiation_also_closes_the_participant_row() {
        assert_eq!(
            rollback_steps(JoinStage::ParticipantRecorded),
            [
                RollbackStep::CloseConnection,
                RollbackStep::CloseParticipantRow,
                RollbackStep::ReleaseSlot,
                RollbackStep::RemoveEmptyRoom
            ]
        );
    }

    #[test]
    fn every_rollback_frees_the_slot_before_collecting_the_room() {
        for stage in [
            JoinStage::SlotReserved,
            JoinStage::ConnectionBuilt,
            JoinStage::ParticipantRecorded,
        ] {
            let steps = rollback_steps(stage);
            let release = position(steps, RollbackStep::ReleaseSlot);
            let remove = position(steps, RollbackStep::RemoveEmptyRoom);
            assert!(release.is_some(), "{stage:?} leaks its slot");
            assert!(release < remove, "{stage:?} checks the room before freeing");
            assert_eq!(remove, Some(steps.len() - 1));
        }
    }
}
