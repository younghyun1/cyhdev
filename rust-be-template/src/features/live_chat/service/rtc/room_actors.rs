//! Which actors hold a place in one room's call.

use crate::features::live_chat::domain::actor::ChatActorKey;

/// Actor keys with a peer, or a join in flight, in one room.
///
/// Everything a browser learns about a participant is keyed by actor: the
/// stream id in the SDP, PeerState, and the roster. Two peers under one key
/// would share a tile and a media stream on every other client, and either
/// one leaving would remove both there while the other kept publishing. A
/// signed-in account in two tabs has one key, and so do all guests behind one
/// address. Admitting one peer per key keeps the mapping one to one.
///
/// A key is reserved only by a join that already holds one of the room's
/// capped participant slots, and is released with that slot, so the set never
/// holds more keys than the room admits participants.
#[derive(Default)]
pub(super) struct RoomActors {
    keys: scc::HashSet<ChatActorKey>,
}

impl RoomActors {
    /// Claim `key` for one peer. False when another peer already holds it.
    pub(super) fn reserve(&self, key: &ChatActorKey) -> bool {
        self.keys.insert_sync(key.clone()).is_ok()
    }

    /// Give `key` back. Releasing a key nobody holds does nothing.
    pub(super) fn release(&self, key: &ChatActorKey) {
        let _ = self.keys.remove_sync(key);
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::super::room::RtcRoom;
    use super::*;

    #[test]
    fn a_key_admits_one_holder_until_it_is_released() {
        let actors = RoomActors::default();
        let user = ChatActorKey::User(Uuid::from_u128(7));
        let guest = ChatActorKey::Guest("5f0c1e2d3b4a6978".to_owned());

        assert!(actors.reserve(&user));
        assert!(!actors.reserve(&user));
        // Another actor is unaffected.
        assert!(actors.reserve(&guest));
        assert!(!actors.reserve(&guest));

        actors.release(&user);
        assert!(actors.reserve(&user));
        assert!(!actors.reserve(&guest));
    }

    #[test]
    fn releasing_an_absent_key_is_harmless() {
        let actors = RoomActors::default();
        let user = ChatActorKey::User(Uuid::from_u128(7));
        actors.release(&user);
        assert!(actors.reserve(&user));
    }

    #[test]
    fn a_room_gives_the_key_back_together_with_the_slot() {
        let (broadcast_tx, _) = tokio::sync::broadcast::channel(1);
        let room = RtcRoom::new("main".to_owned(), Uuid::from_u128(1), broadcast_tx, 2);
        let user = ChatActorKey::User(Uuid::from_u128(7));

        assert!(room.try_reserve());
        assert!(room.try_reserve_actor(&user));
        // A second connection of the same actor finds a free slot but not
        // the key, and returns the slot it took.
        assert!(room.try_reserve());
        assert!(!room.try_reserve_actor(&user));
        room.release_slot();
        assert_eq!(room.occupancy(), 1);

        // Leaving, or a failed join, frees both for the next attempt.
        room.release_participant(&user);
        assert_eq!(room.occupancy(), 0);
        assert!(room.try_reserve());
        assert!(room.try_reserve_actor(&user));
    }
}
