//! Rate bound on the RTP one published track may push through the SFU.
//!
//! The SFU re-encrypts and sends every packet it forwards once per other
//! participant, so an unmetered publisher sets the amount of work the server
//! does for everyone. The transport library bounds how many received packets
//! it queues for a track (it drops beyond 256) but not how fast they arrive.
//! A token bucket per published track caps the forwarded rate; packets above
//! it are dropped before fan-out.

use std::time::Duration;

use tokio::time::Instant;

use crate::features::live_chat::domain::rtc::MediaKind;

/// Sustained rates one published track may forward. The bucket holds one
/// second of each, so a burst of that size passes at once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct RtpIngressBudget {
    pub(super) packets_per_second: u32,
    pub(super) bytes_per_second: u32,
}

/// Video: 8 Mbit/s and 2,000 packets per second.
///
/// The browser requests 1280x720 at 30 frames per second and sets no bitrate
/// of its own, so the sender's defaults apply: Chromium and Safari cap a
/// single camera stream at 2.5 Mbit/s whatever its resolution, and Firefox
/// caps 720p at 2.5 Mbit/s and 1080p at 5 Mbit/s. Their pacers release a
/// keyframe at no more than 2.5 times the target rate, 6.25 Mbit/s for the
/// usual cap, which stays below the refill rate, so a conforming sender never
/// drains the bucket. At the 2.5 Mbit/s cap a sender emits roughly 300
/// packets per second, and 650 while pacing a keyframe.
const VIDEO_BUDGET: RtpIngressBudget = RtpIngressBudget {
    packets_per_second: 2_000,
    bytes_per_second: 1_000_000,
};

/// Audio: 1 Mbit/s and 500 packets per second. Opus tops out at 510 kbit/s
/// and, at its shortest 2.5 ms frame, 400 packets per second; browsers send
/// about 32 kbit/s in 50 packets per second.
const AUDIO_BUDGET: RtpIngressBudget = RtpIngressBudget {
    packets_per_second: 500,
    bytes_per_second: 125_000,
};

impl RtpIngressBudget {
    pub(super) const fn for_kind(kind: MediaKind) -> Self {
        match kind {
            MediaKind::Audio => AUDIO_BUDGET,
            MediaKind::Video => VIDEO_BUDGET,
        }
    }
}

/// Tokens are tracked in billionths so refill needs no floating point: one
/// nanosecond earns `rate` of them.
const NANO: u64 = 1_000_000_000;
/// Spacing between drop reports, so a flood cannot turn into log volume.
const DROP_REPORT_INTERVAL: Duration = Duration::from_secs(5);

/// Token bucket over packets and bytes for one published track.
pub(super) struct RtpIngressLimiter {
    budget: RtpIngressBudget,
    packet_tokens: u64,
    byte_tokens: u64,
    refilled_at: Instant,
    dropped: u64,
    reported_at: Option<Instant>,
}

impl RtpIngressLimiter {
    /// A limiter with full buckets.
    pub(super) fn new(budget: RtpIngressBudget, now: Instant) -> Self {
        Self {
            budget,
            packet_tokens: u64::from(budget.packets_per_second) * NANO,
            byte_tokens: u64::from(budget.bytes_per_second) * NANO,
            refilled_at: now,
            dropped: 0,
            reported_at: None,
        }
    }

    /// Whether a packet of `bytes` may be forwarded now. A refused packet is
    /// counted and spends nothing.
    pub(super) fn admit(&mut self, bytes: usize, now: Instant) -> bool {
        self.refill(now);
        let byte_cost = u64::try_from(bytes)
            .unwrap_or(u64::MAX)
            .saturating_mul(NANO);
        if self.packet_tokens >= NANO && self.byte_tokens >= byte_cost {
            self.packet_tokens -= NANO;
            self.byte_tokens -= byte_cost;
            true
        } else {
            self.dropped = self.dropped.saturating_add(1);
            false
        }
    }

    /// Packets dropped since the last report, at most once per interval and
    /// only when there were any.
    pub(super) fn take_drop_report(&mut self, now: Instant) -> Option<u64> {
        if self.dropped == 0 {
            return None;
        }
        let due = match self.reported_at {
            Some(reported_at) => now.saturating_duration_since(reported_at) >= DROP_REPORT_INTERVAL,
            None => true,
        };
        if !due {
            return None;
        }
        self.reported_at = Some(now);
        Some(std::mem::take(&mut self.dropped))
    }

    fn refill(&mut self, now: Instant) {
        // A second or more refills both buckets completely; clamping keeps
        // the products below within u64.
        let elapsed_nanos = now
            .saturating_duration_since(self.refilled_at)
            .as_nanos()
            .min(u128::from(NANO));
        let elapsed_nanos = u64::try_from(elapsed_nanos).unwrap_or(NANO);
        self.packet_tokens = refilled(
            self.packet_tokens,
            elapsed_nanos,
            self.budget.packets_per_second,
        );
        self.byte_tokens = refilled(
            self.byte_tokens,
            elapsed_nanos,
            self.budget.bytes_per_second,
        );
        self.refilled_at = now;
    }
}

/// Tokens after `elapsed_nanos` at `rate` per second, capped at one second's worth.
fn refilled(tokens: u64, elapsed_nanos: u64, rate: u32) -> u64 {
    let rate = u64::from(rate);
    tokens
        .saturating_add(elapsed_nanos.saturating_mul(rate))
        .min(rate * NANO)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUDGET: RtpIngressBudget = RtpIngressBudget {
        packets_per_second: 100,
        bytes_per_second: 50_000,
    };

    #[test]
    fn a_burst_of_one_second_passes_and_the_excess_is_dropped() {
        let start = Instant::now();
        let mut limiter = RtpIngressLimiter::new(BUDGET, start);
        for _ in 0..100 {
            assert!(limiter.admit(200, start));
        }
        assert!(!limiter.admit(200, start));
        assert!(!limiter.admit(200, start));
        assert_eq!(limiter.take_drop_report(start), Some(2));
    }

    #[test]
    fn tokens_return_at_the_sustained_rate() {
        let start = Instant::now();
        let mut limiter = RtpIngressLimiter::new(BUDGET, start);
        for _ in 0..100 {
            assert!(limiter.admit(200, start));
        }
        // A tenth of a second earns ten packets, and no more.
        let later = start + Duration::from_millis(100);
        for _ in 0..10 {
            assert!(limiter.admit(200, later));
        }
        assert!(!limiter.admit(200, later));
        // A long pause refills the bucket and never beyond its capacity.
        let rested = later + Duration::from_secs(60);
        for _ in 0..100 {
            assert!(limiter.admit(200, rested));
        }
        assert!(!limiter.admit(200, rested));
    }

    #[test]
    fn a_steady_sender_at_the_rate_is_never_dropped() {
        let start = Instant::now();
        let mut limiter = RtpIngressLimiter::new(BUDGET, start);
        // Exactly the sustained rate, one packet every 10 ms, for 20 seconds.
        for packet in 0..2_000_u32 {
            let now = start + Duration::from_micros(u64::from(packet) * 10_000);
            assert!(limiter.admit(500, now), "packet {packet} was dropped");
        }
        assert_eq!(
            limiter.take_drop_report(start + Duration::from_secs(20)),
            None
        );
    }

    #[test]
    fn bytes_bound_large_packets_before_the_packet_count_does() {
        let start = Instant::now();
        let mut limiter = RtpIngressLimiter::new(BUDGET, start);
        // 50,000 bytes of budget hold 40 packets of 1,250 bytes.
        for _ in 0..40 {
            assert!(limiter.admit(1_250, start));
        }
        assert!(!limiter.admit(1_250, start));
        // A refused packet spent nothing, so a small one still passes.
        assert!(limiter.admit(0, start));
    }

    #[test]
    fn drop_reports_are_spaced_and_cumulative() {
        let start = Instant::now();
        let mut limiter = RtpIngressLimiter::new(BUDGET, start);
        assert_eq!(limiter.take_drop_report(start), None);
        for _ in 0..103 {
            let _ = limiter.admit(200, start);
        }
        assert_eq!(limiter.take_drop_report(start), Some(3));
        assert!(!limiter.admit(200, start));
        let soon = start + Duration::from_millis(100);
        assert_eq!(limiter.take_drop_report(soon), None);
        let _ = limiter.admit(60_000, soon);
        let later = start + DROP_REPORT_INTERVAL;
        assert_eq!(limiter.take_drop_report(later), Some(2));
    }

    #[test]
    fn budgets_leave_room_above_what_browsers_send() {
        let video = RtpIngressBudget::for_kind(MediaKind::Video);
        // Above the pacing peak of the 2.5 Mbit/s default cap: 6.25 Mbit/s.
        assert!(video.bytes_per_second * 8 >= 6_250_000);
        assert!(video.packets_per_second >= 1_000);
        let audio = RtpIngressBudget::for_kind(MediaKind::Audio);
        // Above the Opus maximum of 510 kbit/s in 400 packets per second.
        assert!(audio.bytes_per_second * 8 >= 510_000);
        assert!(audio.packets_per_second >= 400);
    }
}
