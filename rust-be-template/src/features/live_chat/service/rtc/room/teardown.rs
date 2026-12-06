//! Ending a peer's place in the room, once, from whichever path gets there first.

use std::{sync::Arc, time::Duration};

use tracing::{debug, warn};
use uuid::Uuid;

use super::RtcRoom;
use crate::features::live_chat::{
    domain::rtc::{
        RTC_ERROR_PEER_DROPPED, RTC_ERROR_PEER_DROPPED_MESSAGE, RtcPeerPhase, RtcServerSignal,
    },
    service::rtc::peer::RtcPeer,
};

/// Longest a leave waits for a teardown another task is running. Closing a
/// peer connection takes milliseconds; this only bounds a stuck close.
const TEARDOWN_WAIT: Duration = Duration::from_secs(5);

impl RtcRoom {
    /// Remove a peer and run its teardown exactly once: broadcast Left, close the
    /// peer connection, and release its reserved slot and actor key. Idempotent across the
    /// WS-disconnect and connection-failed paths (the `begin_teardown` guard and
    /// the single registry removal ensure the broadcast/close/release run once).
    pub async fn teardown_peer(&self, connection_id: Uuid) {
        self.teardown_peer_with_deleted_user(connection_id, None)
            .await;
    }

    /// The connection's own leave: tear its peer down, or, when another task
    /// already is, wait until that teardown has given the slot and actor key
    /// back. `deleted_user_id` anonymizes the final event of a deleted account.
    ///
    /// The SFU also tears peers down on its own (failed media, a full signal
    /// queue, a description too large to send), and the client learns of it
    /// and may leave and join again at once. Its rejoin follows this call on
    /// the same reader task, so returning before the key is free would refuse
    /// it as if the actor were in the call from another tab or device.
    pub async fn leave_peer(&self, peer: &RtcPeer, deleted_user_id: Option<Uuid>) {
        self.teardown_peer_with_deleted_user(peer.connection_id, deleted_user_id)
            .await;
        if !peer.wait_for_teardown(TEARDOWN_WAIT).await {
            warn!(
                connection_id = %peer.connection_id,
                room_key = %self.room_key,
                "RTC peer teardown did not finish in time; a rejoin may be refused"
            );
        }
    }

    async fn teardown_peer_with_deleted_user(
        &self,
        connection_id: Uuid,
        deleted_user_id: Option<Uuid>,
    ) {
        if let Some(peer) = self.remove_peer(connection_id).await
            && peer.begin_teardown()
        {
            let mut participant = peer.participant();
            if let Some(user_id) = deleted_user_id {
                let _ = participant.actor.anonymize_deleted_user(user_id);
            }
            peer.close().await;
            let publications = Arc::new(peer.publications_snapshot().await);
            // Per-subscriber tasks, as in fan-out: the departing peer's slot and
            // Left event must not wait on other participants' renegotiation.
            for subscriber in self.other_peers(connection_id).await {
                let publications = Arc::clone(&publications);
                tokio::spawn(async move {
                    if subscriber.unsubscribe_from(&publications).await {
                        subscriber.renegotiate().await;
                    }
                });
            }
            // The peer's own key, not the anonymized copy that is broadcast.
            self.release_participant(&peer.actor.actor_key);
            self.broadcast_peer_state(&participant, RtcPeerPhase::Left);
            peer.finish_teardown();
        }
    }

    /// In-memory teardown for a peer whose connection failed. The authoritative
    /// teardown (with DB participant-leave and room GC) runs on WS disconnect;
    /// this keeps the registry correct if media dies while the socket lingers.
    ///
    /// The client is told first, on its own signal queue, because nothing
    /// else reaches it: the Left broadcast names an actor, not a connection,
    /// so a client cannot tell from it that its own call ended. A queue that
    /// overflowed cannot take the error; that client learns from the reply
    /// to its next call signal instead.
    pub async fn handle_peer_dropped(self: &Arc<Self>, connection_id: Uuid) {
        if let Some(peer) = self.get_peer(connection_id).await {
            let _ = peer.send_signal(RtcServerSignal::Error {
                code: RTC_ERROR_PEER_DROPPED.to_owned(),
                message: RTC_ERROR_PEER_DROPPED_MESSAGE.to_owned(),
            });
        }
        self.teardown_peer(connection_id).await;
        debug!(
            connection_id = %connection_id,
            room_key = %self.room_key,
            "RTC peer dropped (connection failed)"
        );
    }
}

#[cfg(test)]
#[path = "teardown_tests.rs"]
mod tests;
