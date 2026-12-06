//! Joining a call: reserve a room slot, build the peer connection, record the
//! participant, and answer the client's offer. A step that fails undoes every
//! step completed before it, through one rollback.

use std::sync::Arc;

use tokio::sync::mpsc;
use tracing::error;
use uuid::Uuid;
use webrtc::peer_connection::PeerConnection;

use crate::features::live_chat::{
    domain::{
        message::DEFAULT_LIVE_CHAT_ROOM,
        rtc::{RtcPeerPhase, RtcServerSignal},
    },
    service::rtc::{
        peer::{RtcPeer, RtcPeerEventHandler, RtcPeerIdentity},
        room::{RtcRoom, RtcRoomAcquire},
    },
};

use super::rtc::{JoinedCall, RtcSession, RtcSessionState};

/// The undo plan lives apart so its ordering can be tested without a peer.
mod rollback;

use rollback::{JoinStage, RollbackStep, rollback_steps};

/// Bound on the per-peer outbound signal channel (SDP/ICE to one client).
const RTC_SIGNAL_QUEUE: usize = 64;

/// Why a join was refused, as reported to the client.
struct JoinFailure {
    code: &'static str,
    message: &'static str,
}

impl JoinFailure {
    const fn new(code: &'static str, message: &'static str) -> Self {
        Self { code, message }
    }
}

/// The connection a failed join must close: bare until the peer wraps it,
/// then through the peer so its tasks stop too.
enum JoinConnection {
    Bare(Arc<dyn PeerConnection>),
    Peer(Arc<RtcPeer>),
}

/// What a join in progress has acquired so far.
struct JoinAttempt {
    room: Arc<RtcRoom>,
    connection: Option<JoinConnection>,
    participant_id: Option<Uuid>,
}

impl JoinAttempt {
    fn stage(&self) -> JoinStage {
        match (&self.connection, self.participant_id) {
            (None, _) => JoinStage::SlotReserved,
            (Some(_), None) => JoinStage::ConnectionBuilt,
            (Some(_), Some(_)) => JoinStage::ParticipantRecorded,
        }
    }
}

impl RtcSession {
    pub(super) async fn handle_join(&mut self, sdp: String, want_audio: bool, want_video: bool) {
        if self.live().is_some() {
            // A second Join cannot be applied to the live peer, and ignoring
            // it would leave a client that expects an answer waiting forever.
            // The client ends its attempt and sends Leave, which brings both
            // sides back to idle.
            self.send_error("duplicate_join", "This connection is already in the call.")
                .await;
            return;
        }
        // A peer the SFU tore down (failed media or an overflowing signal
        // queue) still holds its participant row; close it before rejoining.
        self.leave().await;

        let call = match self.try_join(sdp, want_audio, want_video).await {
            Ok(call) => call,
            Err(failure) => {
                self.send_error(failure.code, failure.message).await;
                return;
            }
        };
        let room = Arc::clone(&call.room);
        let peer = Arc::clone(&call.peer);
        self.state = RtcSessionState::Joined(call);

        let participants = room.roster().await;
        let _ = peer.send_signal(RtcServerSignal::Roster { participants });
        room.broadcast_peer_state(&peer.participant(), RtcPeerPhase::Joined);

        // Deliver existing publishers to the newcomer (SFU-offered renegotiation).
        room.subscribe_new_peer(peer).await;
    }

    /// Build this connection's peer and register it in the room. On failure
    /// nothing is left behind: every acquired resource is released first.
    async fn try_join(
        &self,
        sdp: String,
        want_audio: bool,
        want_video: bool,
    ) -> Result<JoinedCall, JoinFailure> {
        let Some(engine) = self.service.rtc.engine() else {
            return Err(JoinFailure::new("rtc_disabled", "Calls are not available."));
        };
        if self
            .service
            .is_actor_banned(self.actor.user_id, self.client_ip)
            .await
        {
            return Err(JoinFailure::new("banned", "Live chat access denied."));
        }

        // Acquire reserves a participant slot and this actor's key atomically
        // (enforces the cap and one peer per actor, and keeps the room alive
        // against concurrent GC). From here on a failure must go through
        // `abort_join` so the reservation is not leaked.
        let room = match self
            .service
            .rtc
            .acquire_room(DEFAULT_LIVE_CHAT_ROOM, &self.actor)
            .await
        {
            RtcRoomAcquire::Acquired(room) => room,
            RtcRoomAcquire::Full => {
                return Err(JoinFailure::new("room_full", "The call is full."));
            }
            RtcRoomAcquire::ActorPresent => {
                return Err(JoinFailure::new(
                    "already_in_call",
                    "You are already in this call from another tab or device. Guests on one network address count as one participant; sign in to join separately.",
                ));
            }
            RtcRoomAcquire::Unavailable => {
                return Err(JoinFailure::new(
                    "rtc_unavailable",
                    "Call could not be started.",
                ));
            }
        };
        let mut attempt = JoinAttempt {
            room,
            connection: None,
            participant_id: None,
        };

        let peer_event_handler = RtcPeerEventHandler::new();
        let pc = match engine.new_peer_connection(peer_event_handler.clone()).await {
            Ok(pc) => pc,
            Err(e) => {
                error!(error = %e, "Failed to create RTC peer connection");
                let failure = JoinFailure::new("rtc_unavailable", "Call could not be started.");
                return Err(self.abort_join(attempt, failure).await);
            }
        };
        attempt.connection = Some(JoinConnection::Bare(Arc::clone(&pc)));

        let participant_id = match self
            .service
            .rtc
            .participant_join(attempt.room.call_id, &self.actor, want_audio, want_video)
            .await
        {
            Some(id) => id,
            None => {
                let failure = JoinFailure::new("persist_failed", "Call could not be started.");
                return Err(self.abort_join(attempt, failure).await);
            }
        };
        attempt.participant_id = Some(participant_id);

        let (rtc_signal_tx, rtc_signal_rx) = mpsc::channel::<RtcServerSignal>(RTC_SIGNAL_QUEUE);
        self.spawn_signal_relay(rtc_signal_rx, Arc::downgrade(&attempt.room));

        let peer = RtcPeer::new(
            RtcPeerIdentity {
                connection_id: self.connection_id,
                actor: self.actor.clone(),
                participant_id,
            },
            pc,
            rtc_signal_tx,
            engine.candidate_policy(),
            want_audio,
            want_video,
        );
        peer.attach_handlers(&peer_event_handler, Arc::downgrade(&attempt.room))
            .await;
        attempt.connection = Some(JoinConnection::Peer(Arc::clone(&peer)));

        let answer = match peer.answer_join_offer(sdp).await {
            Some(answer) => answer,
            None => {
                let failure = JoinFailure::new("sdp_failed", "Could not negotiate the call.");
                return Err(self.abort_join(attempt, failure).await);
            }
        };
        // The queue is new, so it only rejects when the connection is closing.
        let _ = peer.send_signal(RtcServerSignal::Answer { sdp: answer });

        attempt.room.register_peer(Arc::clone(&peer)).await;
        Ok(JoinedCall {
            room: attempt.room,
            peer,
            participant_id,
        })
    }

    /// Undo a failed join and hand back the failure to report.
    async fn abort_join(&self, attempt: JoinAttempt, failure: JoinFailure) -> JoinFailure {
        for step in rollback_steps(attempt.stage()) {
            match step {
                RollbackStep::CloseConnection => match &attempt.connection {
                    Some(JoinConnection::Bare(pc)) => {
                        if let Err(e) = pc.close().await {
                            error!(error = %e, "Failed to close peer connection after a failed join");
                        }
                    }
                    Some(JoinConnection::Peer(peer)) => peer.close().await,
                    None => {}
                },
                RollbackStep::CloseParticipantRow => {
                    if let Some(participant_id) = attempt.participant_id {
                        self.service.rtc.participant_leave(participant_id).await;
                    }
                }
                RollbackStep::ReleaseReservation => {
                    attempt.room.release_participant(&self.actor.actor_key);
                }
                RollbackStep::RemoveEmptyRoom => {
                    self.service
                        .rtc
                        .remove_room_if_empty(&attempt.room.room_key)
                        .await;
                }
            }
        }
        failure
    }
}
