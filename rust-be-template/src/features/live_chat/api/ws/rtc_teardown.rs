//! Leaving a call and relaying one peer's signals to its WebSocket.

use std::sync::Arc;

use tokio::sync::mpsc;

use crate::features::live_chat::{
    domain::rtc::RtcServerSignal, service::cache::LiveChatServerEvent,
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

    pub(super) fn spawn_signal_relay(&self, mut receiver: mpsc::Receiver<RtcServerSignal>) {
        let out = self.out.clone();
        let service = Arc::clone(&self.service);
        let wire_protocol = self.wire_protocol;
        tokio::spawn(async move {
            while let Some(signal) = receiver.recv().await {
                let mut event = LiveChatServerEvent::Rtc(signal);
                service.cache.anonymize_event_for_public(&mut event);
                if let Some(message) = encode_event(&event, wire_protocol)
                    && out.send(message).await.is_err()
                {
                    break;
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
