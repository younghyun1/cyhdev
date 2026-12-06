//! A room's SFU state: the set of connected peers plus the broadcast handle
//! used to publish roster/peer-state changes to every live-chat connection.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use tokio::sync::broadcast;
use tracing::debug;
use uuid::Uuid;

use super::peer::RtcPeer;
use super::publication::RtcPublication;
use super::room_actors::RoomActors;
use crate::features::live_chat::{
    domain::actor::ChatActorKey,
    domain::rtc::{
        RTC_ERROR_PEER_DROPPED, RTC_ERROR_PEER_DROPPED_MESSAGE, RtcParticipant, RtcPeerPhase,
        RtcServerSignal,
    },
    service::cache::{LiveChatBroadcast, LiveChatServerEvent},
};

/// Result of acquiring a room slot for a join: a reserved room, or a refusal.
pub enum RtcRoomAcquire {
    /// A room with a participant slot and the actor's key reserved; give both
    /// back with [`RtcRoom::release_participant`] on every failure and on leave.
    Acquired(Arc<RtcRoom>),
    /// The room is at `max_participants`.
    Full,
    /// Another connection with the same actor key is in the call or joining.
    ActorPresent,
    /// The SFU is disabled or a backing call row could not be opened.
    Unavailable,
}

/// Per-room SFU state. Created on the first join (which opens a `live_chat_calls`
/// row) and removed when empty (which closes it). `call_id` is the backing row.
///
/// `occupancy` is the count of reserved slots (incremented before the expensive
/// join work, decremented on teardown/failure). It is the authority for both the
/// participant cap and room GC, so a slot reserved before a peer is registered
/// keeps the room alive and counted against the cap across `.await` points.
pub struct RtcRoom {
    pub room_key: String,
    pub call_id: Uuid,
    peers: scc::HashMap<Uuid, Arc<RtcPeer>>,
    /// Actor keys holding a slot; see [`RoomActors`].
    actors: RoomActors,
    broadcast_tx: broadcast::Sender<Arc<LiveChatBroadcast>>,
    occupancy: AtomicUsize,
    max_participants: usize,
    removed: AtomicBool,
}

impl RtcRoom {
    /// Construct an empty room backed by the `live_chat_calls` row `call_id`.
    pub fn new(
        room_key: String,
        call_id: Uuid,
        broadcast_tx: broadcast::Sender<Arc<LiveChatBroadcast>>,
        max_participants: usize,
    ) -> Arc<Self> {
        Arc::new(Self {
            room_key,
            call_id,
            peers: scc::HashMap::new(),
            actors: RoomActors::default(),
            broadcast_tx,
            occupancy: AtomicUsize::new(0),
            max_participants,
            removed: AtomicBool::new(false),
        })
    }

    /// Try to reserve a participant slot, failing if the room is at capacity.
    /// Atomic against concurrent joins, so the cap is enforced (not advisory).
    /// Only the registry reserves a bare slot; a join holds a slot and its
    /// actor key together.
    pub(super) fn try_reserve(&self) -> bool {
        let mut current = self.occupancy.load(Ordering::SeqCst);
        loop {
            if current >= self.max_participants {
                return false;
            }
            match self.occupancy.compare_exchange(
                current,
                current + 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return true,
                Err(observed) => current = observed,
            }
        }
    }

    /// Claim the actor's key for a join that already holds a slot. False when
    /// another peer of the same actor is in the call or joining.
    pub(super) fn try_reserve_actor(&self, actor_key: &ChatActorKey) -> bool {
        self.actors.reserve(actor_key)
    }

    /// Give back everything a join reserved: the actor's key, then the slot.
    /// The key goes first so the actor is never refused a slot it just freed.
    /// Every path that ends a reservation calls this, so the two cannot be
    /// released apart and a leaked key cannot lock an actor out of the room.
    pub fn release_participant(&self, actor_key: &ChatActorKey) {
        self.actors.release(actor_key);
        self.release_slot();
    }

    /// Release a previously reserved slot. Saturating so it never underflows.
    pub(super) fn release_slot(&self) {
        let _ = self
            .occupancy
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |value| {
                value.checked_sub(1)
            });
    }

    /// Current reserved-slot count (peers plus in-flight joins).
    pub fn occupancy(&self) -> usize {
        self.occupancy.load(Ordering::SeqCst)
    }

    /// Mark the room as removed from the registry, so an in-flight acquirer that
    /// already holds this `Arc` releases its slot and retries instead of joining
    /// a GC'd room whose call row was closed.
    pub fn mark_removed(&self) {
        self.removed.store(true, Ordering::SeqCst);
    }

    /// Whether the room has been removed from the registry.
    pub fn is_removed(&self) -> bool {
        self.removed.load(Ordering::SeqCst)
    }

    /// Register a joined peer under its connection id.
    pub async fn register_peer(&self, peer: Arc<RtcPeer>) {
        let _ = self.peers.insert_async(peer.connection_id, peer).await;
    }

    /// Look up a peer by its connection id.
    pub async fn get_peer(&self, connection_id: Uuid) -> Option<Arc<RtcPeer>> {
        self.peers
            .read_async(&connection_id, |_, peer| peer.clone())
            .await
    }

    /// Roster snapshot of all current participants.
    pub async fn roster(&self) -> Vec<RtcParticipant> {
        let mut participants = Vec::new();
        self.peers
            .iter_async(|_, peer| {
                participants.push(peer.participant());
                true
            })
            .await;
        participants
    }

    /// Subscribe a newly joined peer to every existing publisher's current
    /// publications, then renegotiate the new peer once if anything was added.
    pub async fn subscribe_new_peer(&self, new_peer: Arc<RtcPeer>) {
        let others = self.other_peers(new_peer.connection_id).await;
        let mut added_any = false;
        for other in others {
            for publication in other.publications_snapshot().await {
                if new_peer.subscribe_to(publication).await {
                    added_any = true;
                }
            }
        }
        if added_any {
            new_peer.renegotiate().await;
        }
    }

    /// Fan a publisher's newly arrived publication out to all other peers, then
    /// renegotiate each subscriber that accepted it. Each subscriber runs in
    /// its own task so one slow or wedged peer cannot delay the rest; the
    /// per-peer `subscribed` lock and negotiation state keep each peer's work
    /// ordered and coalesced.
    pub async fn fan_out_track(&self, publisher_id: Uuid, publication: Arc<RtcPublication>) {
        for subscriber in self.other_peers(publisher_id).await {
            let publication = Arc::clone(&publication);
            tokio::spawn(async move {
                if subscriber.subscribe_to(publication).await {
                    subscriber.renegotiate().await;
                }
            });
        }
    }

    /// Broadcast a peer-state change (join/update/leave) to every connection.
    pub fn broadcast_peer_state(&self, participant: &RtcParticipant, phase: RtcPeerPhase) {
        let event = LiveChatServerEvent::Rtc(RtcServerSignal::PeerState {
            actor: participant.actor.clone(),
            phase,
            mic_on: participant.mic_on,
            cam_on: participant.cam_on,
        });
        let _ = self.broadcast_tx.send(LiveChatBroadcast::new(event));
    }

    /// Remove a peer from the registry, returning it if it was present.
    pub async fn remove_peer(&self, connection_id: Uuid) -> Option<Arc<RtcPeer>> {
        self.peers
            .remove_async(&connection_id)
            .await
            .map(|(_, peer)| peer)
    }

    /// Remove a peer and run its teardown exactly once: broadcast Left, close the
    /// peer connection, and release its reserved slot and actor key. Idempotent across the
    /// WS-disconnect and connection-failed paths (the `begin_teardown` guard and
    /// the single registry removal ensure the broadcast/close/release run once).
    pub async fn teardown_peer(&self, connection_id: Uuid) {
        self.teardown_peer_with_deleted_user(connection_id, None)
            .await;
    }

    /// Tear down a deleted user's peer with an already-anonymized final event.
    pub async fn teardown_deleted_user_peer(&self, connection_id: Uuid, user_id: Uuid) {
        self.teardown_peer_with_deleted_user(connection_id, Some(user_id))
            .await;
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

    async fn other_peers(&self, exclude: Uuid) -> Vec<Arc<RtcPeer>> {
        let mut peers = Vec::new();
        self.peers
            .iter_async(|_, peer| {
                if peer.connection_id != exclude {
                    peers.push(peer.clone());
                }
                true
            })
            .await;
        peers
    }
}
