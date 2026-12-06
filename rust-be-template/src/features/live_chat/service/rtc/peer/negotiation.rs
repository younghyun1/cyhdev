//! SDP exchange and the coalescing renegotiation state machine for [`RtcPeer`].
//!
//! Split out of `peer.rs` to keep that file under the size limit. As a descendant
//! of `rtc::peer` this module may access `RtcPeer`'s private fields.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;
use tracing::{debug, error, warn};
use webrtc::peer_connection::RTCSessionDescription;

use super::RtcPeer;
use crate::features::live_chat::domain::rtc::RtcServerSignal;

/// How long an unanswered SFU offer stays authoritative. Past this the offer is
/// treated as stale and replaced on the next renegotiation, so a client that
/// never returns an answer (backgrounded tab, lost answer) cannot permanently
/// wedge the peer's negotiation.
const STALE_OFFER_TIMEOUT: Duration = Duration::from_secs(10);

/// Coalescing renegotiation state: either no SFU offer is outstanding, or one
/// is awaiting the client's answer.
#[derive(Debug, Default, Eq, PartialEq)]
pub(super) enum NegotiationState {
    #[default]
    Stable,
    AwaitingAnswer {
        /// When the outstanding offer was made, so a never-answered offer
        /// (backgrounded tab, lost answer) goes stale and is replaced on the
        /// next renegotiation rather than wedging the peer forever.
        offered_at: Instant,
        /// A renegotiation was requested while this offer was outstanding and
        /// must run once the answer arrives. A replacement offer is built from
        /// the connection's current tracks, so it starts with nothing to replay.
        replay: bool,
    },
}

#[derive(Debug, Eq, PartialEq)]
enum OfferStart {
    Start,
    /// A fresh offer is outstanding; this request replays after its answer.
    Coalesced,
    /// The outstanding offer went unanswered too long and is replaced.
    ReplaceStale,
}

impl NegotiationState {
    fn begin_offer(&mut self, now: Instant) -> OfferStart {
        let fresh = Self::AwaitingAnswer {
            offered_at: now,
            replay: false,
        };
        match self {
            Self::Stable => {
                *self = fresh;
                OfferStart::Start
            }
            Self::AwaitingAnswer { offered_at, replay } => {
                if now.saturating_duration_since(*offered_at) < STALE_OFFER_TIMEOUT {
                    *replay = true;
                    OfferStart::Coalesced
                } else {
                    *self = fresh;
                    OfferStart::ReplaceStale
                }
            }
        }
    }

    /// Settle the outstanding offer; true when a coalesced request must replay.
    fn finish_offer(&mut self) -> bool {
        match std::mem::take(self) {
            Self::Stable => false,
            Self::AwaitingAnswer { replay, .. } => replay,
        }
    }

    /// Drop an offer that was never delivered, along with any replay it owed:
    /// the next renegotiation builds a complete offer from current tracks.
    fn abandon_offer(&mut self) {
        *self = Self::Stable;
    }

    fn is_awaiting_answer(&self) -> bool {
        matches!(self, Self::AwaitingAnswer { .. })
    }
}

impl RtcPeer {
    /// Apply the client's join offer and produce the SFU answer SDP.
    pub async fn answer_join_offer(&self, offer_sdp: String) -> Option<String> {
        let offer_sdp = self
            .candidate_policy
            .sanitize_remote_sdp(&offer_sdp)
            .into_owned();
        let offer = match RTCSessionDescription::offer(offer_sdp) {
            Ok(offer) => offer,
            Err(e) => {
                error!(error = %e, "Invalid join offer SDP");
                return None;
            }
        };
        if let Err(e) = self.pc.set_remote_description(offer).await {
            error!(error = %e, "set_remote_description(offer) failed");
            return None;
        }
        let answer = match self.pc.create_answer(None).await {
            Ok(answer) => answer,
            Err(e) => {
                error!(error = %e, "create_answer failed");
                return None;
            }
        };
        if let Err(e) = self.pc.set_local_description(answer.clone()).await {
            error!(error = %e, "set_local_description(answer) failed");
            return None;
        }
        Some(answer.sdp)
    }

    /// Start (or coalesce) an SFU-initiated renegotiation offer. If an offer is
    /// already outstanding and still fresh, the request is marked for replay
    /// when the answer arrives; if the outstanding offer has gone stale (never
    /// answered) it is replaced. The offer is queued without waiting.
    pub async fn renegotiate(self: &Arc<Self>) {
        // Spawned fan-out or teardown work can outlive this peer's teardown.
        if self.is_torn_down() {
            return;
        }
        match self.negotiation.lock().await.begin_offer(Instant::now()) {
            OfferStart::Coalesced => return,
            OfferStart::ReplaceStale => warn!(
                connection_id = %self.connection_id,
                "Replacing stale unanswered renegotiation offer"
            ),
            OfferStart::Start => {}
        }

        let offer = match self.pc.create_offer(None).await {
            Ok(offer) => offer,
            Err(e) => {
                error!(error = %e, "create_offer (renegotiation) failed");
                self.negotiation.lock().await.abandon_offer();
                return;
            }
        };
        if let Err(e) = self.pc.set_local_description(offer.clone()).await {
            error!(error = %e, "set_local_description (renegotiation offer) failed");
            self.negotiation.lock().await.abandon_offer();
            return;
        }
        if !self.send_signal(RtcServerSignal::Offer { sdp: offer.sdp }) {
            self.negotiation.lock().await.abandon_offer();
        }
    }

    /// Apply a client answer to an SFU renegotiation offer, then replay a
    /// pending renegotiation if one was requested while the offer was in flight.
    /// An answer with no outstanding offer is ignored: applying it would fail
    /// or, worse, replay pending work the client never asked for.
    pub async fn accept_answer(self: &Arc<Self>, sdp: String) {
        if !self.negotiation.lock().await.is_awaiting_answer() {
            debug!(connection_id = %self.connection_id, "Ignored RTC answer without an outstanding offer");
            return;
        }
        let sdp = self.candidate_policy.sanitize_remote_sdp(&sdp).into_owned();
        match RTCSessionDescription::answer(sdp) {
            Ok(answer) => {
                if let Err(e) = self.pc.set_remote_description(answer).await {
                    error!(error = %e, "set_remote_description(answer) failed");
                } else {
                    // Subscriptions added in this negotiation round are live
                    // now; ask their publishers for the keyframes that make
                    // the video decodable.
                    self.activate_pending_subscriptions().await;
                }
            }
            Err(e) => error!(error = %e, "Invalid renegotiation answer SDP"),
        }

        let pending = self.negotiation.lock().await.finish_offer();
        if pending {
            self.renegotiate().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_offers_coalesce_and_replay_once() {
        let now = Instant::now();
        let mut state = NegotiationState::default();
        assert_eq!(state.begin_offer(now), OfferStart::Start);
        assert_eq!(state.begin_offer(now), OfferStart::Coalesced);
        assert_eq!(state.begin_offer(now), OfferStart::Coalesced);
        assert!(state.finish_offer());
        assert_eq!(state, NegotiationState::Stable);
        assert!(!state.finish_offer());
    }

    #[test]
    fn unanswered_offers_go_stale() {
        let now = Instant::now();
        let mut state = NegotiationState::default();
        assert_eq!(state.begin_offer(now), OfferStart::Start);
        let later = now + STALE_OFFER_TIMEOUT;
        assert_eq!(state.begin_offer(later), OfferStart::ReplaceStale);
        assert_eq!(
            state,
            NegotiationState::AwaitingAnswer {
                offered_at: later,
                replay: false,
            }
        );
    }

    #[test]
    fn a_replaced_stale_offer_owes_no_replay() {
        let now = Instant::now();
        let mut state = NegotiationState::default();
        assert_eq!(state.begin_offer(now), OfferStart::Start);
        // A request coalesced into the offer that then goes unanswered.
        assert_eq!(state.begin_offer(now), OfferStart::Coalesced);
        let later = now + STALE_OFFER_TIMEOUT;
        assert_eq!(state.begin_offer(later), OfferStart::ReplaceStale);
        // The replacement already carries that request's tracks.
        assert!(!state.finish_offer());

        // A request coalesced into a later offer still replays.
        assert_eq!(state.begin_offer(later), OfferStart::Start);
        assert_eq!(state.begin_offer(later), OfferStart::Coalesced);
        assert!(state.finish_offer());
    }

    #[test]
    fn abandoned_offers_leave_no_outstanding_offer() {
        let now = Instant::now();
        let mut state = NegotiationState::default();
        assert_eq!(state.begin_offer(now), OfferStart::Start);
        state.abandon_offer();
        assert!(!state.is_awaiting_answer());
        assert_eq!(state.begin_offer(now), OfferStart::Start);
    }
}
