//! Per-connection RTC signaling: dispatch client signals to the room/peer and
//! relay the peer's outbound signals onto the connection's writer queue.
//!
//! The SFU mechanics live in `features::live_chat::service::rtc`; this module is the glue
//! between a live-chat WebSocket connection and that peer.

use std::net::IpAddr;
use std::sync::Arc;

use uuid::Uuid;

use crate::features::live_chat::{
    domain::{
        actor::ChatActor,
        rtc::{
            RTC_ERROR_PEER_DROPPED, RTC_ERROR_PEER_DROPPED_MESSAGE, RtcClientSignal, RtcPeerPhase,
        },
    },
    service::{
        live_chat_service::LiveChatService,
        rtc::{peer::RtcPeer, room::RtcRoom},
    },
};

use super::LiveChatWireProtocol;
use super::protocol::OutboundSender;

/// A call this connection has joined: its room, its peer in that room, and
/// the participant row that records the stay.
pub(super) struct JoinedCall {
    pub(super) room: Arc<RtcRoom>,
    pub(super) peer: Arc<RtcPeer>,
    pub(super) participant_id: Uuid,
}

/// Whether the connection is in a call. The parts of a joined call exist
/// together or not at all, so they are one value rather than three options.
pub(super) enum RtcSessionState {
    Idle,
    Joined(JoinedCall),
}

/// RTC state bound to a single live-chat WebSocket connection. Only that
/// connection's reader task uses it, so the state needs no lock.
pub(super) struct RtcSession {
    pub(super) service: Arc<LiveChatService>,
    pub(super) connection_id: Uuid,
    pub(super) actor: ChatActor,
    pub(super) client_ip: IpAddr,
    pub(super) out: OutboundSender,
    pub(super) wire_protocol: LiveChatWireProtocol,
    pub(super) state: RtcSessionState,
}

impl RtcSession {
    pub(super) fn new(
        service: Arc<LiveChatService>,
        connection_id: Uuid,
        actor: ChatActor,
        client_ip: IpAddr,
        out: OutboundSender,
        wire_protocol: LiveChatWireProtocol,
    ) -> Self {
        Self {
            service,
            connection_id,
            actor,
            client_ip,
            out,
            wire_protocol,
            state: RtcSessionState::Idle,
        }
    }

    /// The joined call while its peer is alive.
    ///
    /// The SFU tears a peer down in memory when its media fails or its signal
    /// queue overflows. The session stays joined until [`Self::leave`] closes
    /// the participant row, but signals for the dead peer are dropped rather
    /// than applied to a closed connection.
    pub(super) fn live(&self) -> Option<&JoinedCall> {
        match &self.state {
            RtcSessionState::Joined(call) if !call.peer.is_torn_down() => Some(call),
            RtcSessionState::Joined(_) | RtcSessionState::Idle => None,
        }
    }

    /// Route one inbound client signal.
    pub(super) async fn dispatch(&mut self, signal: RtcClientSignal) {
        if let Some(user_id) = self.actor.user_id
            && self.service.cache.is_connected_user_disabled(user_id)
        {
            self.leave().await;
            self.send_error(
                "account_deleted",
                "This account can no longer use live chat calls.",
            )
            .await;
            return;
        }
        let for_current_call = !matches!(
            signal,
            RtcClientSignal::Join { .. } | RtcClientSignal::Leave
        );
        if for_current_call && self.end_dropped_call().await {
            return;
        }
        match signal {
            RtcClientSignal::Join {
                sdp,
                want_audio,
                want_video,
            } => self.handle_join(sdp, want_audio, want_video).await,
            RtcClientSignal::Answer { sdp } => {
                if let Some(call) = self.live() {
                    call.peer.accept_answer(sdp).await;
                }
            }
            RtcClientSignal::Ice(candidate) => {
                if let Some(call) = self.live() {
                    call.peer.add_ice(candidate).await;
                }
            }
            RtcClientSignal::Leave => self.leave().await,
            RtcClientSignal::MediaState { mic_on, cam_on } => {
                if let Some(call) = self.live() {
                    call.peer.set_media_state(mic_on, cam_on);
                    call.room
                        .broadcast_peer_state(&call.peer.participant(), RtcPeerPhase::Joined);
                }
            }
        }
    }

    /// Close out a call whose peer the SFU already tore down, and tell the
    /// client. Returns whether there was one.
    ///
    /// The room sends the same error when it drops the peer, but it cannot
    /// when the reason was a full signal queue. A client that still sends
    /// answers, candidates, or media state for the dead peer is unaware, so
    /// this reply is the second chance, and leaving here closes the
    /// participant row without waiting for the socket to end.
    async fn end_dropped_call(&mut self) -> bool {
        let dropped = matches!(
            &self.state,
            RtcSessionState::Joined(call) if call.peer.is_torn_down()
        );
        if dropped {
            self.leave().await;
            self.send_error(RTC_ERROR_PEER_DROPPED, RTC_ERROR_PEER_DROPPED_MESSAGE)
                .await;
        }
        dropped
    }

    /// Authoritative teardown on WS disconnect: leave the call if joined.
    pub(super) async fn teardown(&mut self) {
        self.leave().await;
    }
}
