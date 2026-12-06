//! Leaving a call and relaying one peer's signals to its WebSocket.

use std::sync::{Arc, Weak};

use tokio::sync::mpsc;
use tracing::warn;

use crate::features::live_chat::{
    domain::rtc::RtcServerSignal,
    service::{cache::LiveChatServerEvent, rtc::room::RtcRoom},
};

use super::{
    protocol::{encode_event, send_event},
    rtc::{RtcSession, RtcSessionState},
};

impl RtcSession {
    /// Leave the joined call, if any: tear the peer down, close the
    /// participant row, and collect the room when it empties. Idempotent.
    pub(super) async fn leave(&mut self) {
        let RtcSessionState::Joined(call) =
            std::mem::replace(&mut self.state, RtcSessionState::Idle)
        else {
            return;
        };
        let deleted_user_id = self
            .actor
            .user_id
            .filter(|user_id| self.service.cache.is_connected_user_disabled(*user_id));
        match deleted_user_id {
            Some(user_id) => {
                call.room
                    .teardown_deleted_user_peer(self.connection_id, user_id)
                    .await
            }
            None => call.room.teardown_peer(self.connection_id).await,
        }
        self.service
            .rtc
            .participant_leave(call.participant_id)
            .await;
        self.service
            .rtc
            .remove_room_if_empty(&call.room.room_key)
            .await;
    }

    /// Forward this peer's signals to the connection's writer until the peer
    /// or the connection goes away. `room` is the room the peer is joining.
    pub(super) fn spawn_signal_relay(
        &self,
        mut receiver: mpsc::Receiver<RtcServerSignal>,
        room: Weak<RtcRoom>,
    ) {
        let out = self.out.clone();
        let service = Arc::clone(&self.service);
        let wire_protocol = self.wire_protocol;
        let connection_id = self.connection_id;
        tokio::spawn(async move {
            while let Some(signal) = receiver.recv().await {
                let ends_call = ends_call_when_undeliverable(&signal);
                let mut event = LiveChatServerEvent::Rtc(signal);
                service.cache.anonymize_event_for_public(&mut event);
                match encode_event(&event, wire_protocol) {
                    Some(message) => {
                        if out.send(message).await.is_err() {
                            break;
                        }
                    }
                    None if ends_call => {
                        // The description does not fit a signaling frame, and
                        // the next attempt would build the same one. Skipping
                        // it would leave the client waiting while the SFU
                        // re-offers at every stale-offer timeout, so the call
                        // ends here with an error the client can show.
                        warn!(%connection_id, "RTC session description does not fit a signaling frame; ending the call");
                        let error = LiveChatServerEvent::Rtc(RtcServerSignal::Error {
                            code: "sdp_too_large".to_owned(),
                            message: "The call has grown too large to negotiate.".to_owned(),
                        });
                        send_event(&out, &error, wire_protocol).await;
                        if let Some(room) = room.upgrade() {
                            room.teardown_peer(connection_id).await;
                        }
                    }
                    None => {}
                }
            }
        });
    }

    pub(super) async fn send_error(&self, code: &str, message: &str) {
        let event = LiveChatServerEvent::Rtc(RtcServerSignal::Error {
            code: code.to_owned(),
            message: message.to_owned(),
        });
        send_event(&self.out, &event, self.wire_protocol).await;
    }
}

/// Whether losing this signal ends the call. A session description is the
/// one signal negotiation cannot continue without; a candidate or a roster
/// update that fails to encode is only skipped.
fn ends_call_when_undeliverable(signal: &RtcServerSignal) -> bool {
    match signal {
        RtcServerSignal::Offer { .. } | RtcServerSignal::Answer { .. } => true,
        RtcServerSignal::Ice(_)
        | RtcServerSignal::PeerState { .. }
        | RtcServerSignal::Roster { .. }
        | RtcServerSignal::Error { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::live_chat::domain::rtc::RtcIceCandidate;

    #[test]
    fn only_a_lost_session_description_ends_the_call() {
        let sdp = "v=0".to_owned();
        assert!(ends_call_when_undeliverable(&RtcServerSignal::Offer {
            sdp: sdp.clone()
        }));
        assert!(ends_call_when_undeliverable(&RtcServerSignal::Answer {
            sdp
        }));
        assert!(!ends_call_when_undeliverable(&RtcServerSignal::Ice(
            RtcIceCandidate {
                candidate: String::new(),
                sdp_mid: None,
                sdp_mline_index: None,
            }
        )));
        assert!(!ends_call_when_undeliverable(&RtcServerSignal::Roster {
            participants: Vec::new()
        }));
    }
}
