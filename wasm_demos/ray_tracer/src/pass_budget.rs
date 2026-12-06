//! How many trace passes the GPU renderer runs per animation frame. Kept
//! free of browser types so the controller runs under host unit tests.
//!
//! WebGL2 work is asynchronous, so a pass cannot be timed where it is
//! submitted. The only signal is the gap between animation frames: when the
//! GPU falls behind, the browser delivers the next frame one or more display
//! refreshes late. The controller therefore estimates the display interval
//! and treats a gap well above it as a missed refresh. The gaps it is fed are
//! differences of the timestamps the browser passes to animation frame
//! callbacks, which advance in whole refresh intervals; the time at which a
//! callback happens to run jitters within the frame. Comparing the gap with
//! fixed millisecond thresholds does not work: on-time frames of a 60 Hz
//! display are 16.7 ms apart, which a band tuned around that value reads as
//! neither fast nor slow, so the budget could fall after a hiccup and never
//! rise again.

/// Display interval assumed until frames are observed: 60 Hz.
const DEFAULT_INTERVAL_MS: f64 = 1000.0 / 60.0;
/// The estimate stays between a 250 Hz and a 30 Hz display.
const MIN_INTERVAL_MS: f64 = 4.0;
const MAX_INTERVAL_MS: f64 = 34.0;
/// Growth of the estimate per frame while no frame is that short any more,
/// as after moving the window to a slower display. Doubling takes about 350
/// frames; one on-time frame brings the estimate straight back down.
const INTERVAL_RELAXATION: f64 = 1.002;
/// A gap above this multiple of the display interval missed a refresh.
const LATE_FACTOR: f64 = 1.25;
/// One gap longer than this is a hidden tab or a stalled page, not a slow
/// frame. Such gaps in a row are a renderer that cannot keep up at all.
const LONG_GAP_MS: f64 = 250.0;
/// Frames within which a second much shorter gap confirms a faster display.
const SHORT_GAP_MEMORY: u32 = 32;
/// On-time frames required before trying one more pass.
const BASE_HOLD_OFF: u32 = 30;
/// Longest wait between attempts after repeated failures: ten seconds at 60 Hz.
const MAX_HOLD_OFF: u32 = 600;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PassBudget {
    passes: u32,
    max_passes: u32,
    /// Running minimum of recent frame gaps, relaxed upward each frame.
    interval_ms: f64,
    /// The last gap much shorter than the estimate, and its age in frames.
    short_gap_ms: f64,
    short_gap_age: u32,
    /// Gaps above [`LONG_GAP_MS`] since the last shorter one.
    long_gaps: u32,
    on_time_streak: u32,
    /// On-time frames to wait before the next attempt at one more pass.
    hold_off: u32,
    /// A pass was added and has not yet held for a base hold-off.
    probing: bool,
}

impl PassBudget {
    pub(crate) fn new(initial: u32, max_passes: u32) -> Self {
        let max_passes = max_passes.max(1);
        Self {
            passes: initial.clamp(1, max_passes),
            max_passes,
            interval_ms: DEFAULT_INTERVAL_MS,
            short_gap_ms: 0.0,
            short_gap_age: SHORT_GAP_MEMORY,
            long_gaps: 0,
            on_time_streak: 0,
            hold_off: BASE_HOLD_OFF,
            probing: false,
        }
    }

    /// Takes the time since the previous animation frame and returns how
    /// many passes to trace in this one.
    pub(crate) fn next(&mut self, frame_delta_ms: f64) -> u32 {
        if frame_delta_ms > LONG_GAP_MS {
            // Returning to a hidden tab costs nothing. When every frame takes
            // this long, each one after the first sheds a pass; it says
            // nothing about the display, so the estimate is left alone.
            self.long_gaps = self.long_gaps.saturating_add(1);
            if self.long_gaps > 1 {
                self.late();
            }
            return self.passes;
        }
        // Written so that NaN is ignored too: it fails every comparison.
        let usable = frame_delta_ms > 0.0;
        if !usable {
            return self.passes;
        }
        self.long_gaps = 0;
        self.observe_interval(frame_delta_ms);
        if frame_delta_ms > self.interval_ms * LATE_FACTOR {
            self.late();
        } else {
            self.on_time();
        }
        self.passes
    }

    /// Updates the display interval estimate with one usable gap.
    ///
    /// A gap near or above the estimate lowers it at once or lets it relax.
    /// A gap far below it is trusted only when a second one follows within
    /// [`SHORT_GAP_MEMORY`] frames: a single stray short gap would otherwise
    /// make every normal frame look late until the estimate had relaxed
    /// back, which takes seconds.
    fn observe_interval(&mut self, gap_ms: f64) {
        self.short_gap_age = self.short_gap_age.saturating_add(1);
        let relaxed = self.interval_ms * INTERVAL_RELAXATION;
        let estimate = if gap_ms * LATE_FACTOR >= self.interval_ms {
            relaxed.min(gap_ms)
        } else if self.short_gap_age <= SHORT_GAP_MEMORY {
            self.short_gap_age = SHORT_GAP_MEMORY;
            gap_ms.max(self.short_gap_ms)
        } else {
            self.short_gap_ms = gap_ms;
            self.short_gap_age = 0;
            relaxed
        };
        self.interval_ms = estimate.clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS);
    }

    fn late(&mut self) {
        if self.probing {
            // The pass added last did not fit. Wait twice as long before the
            // next attempt, so the budget settles just under the limit
            // instead of dropping a frame every half second.
            self.hold_off = self.hold_off.saturating_mul(2).min(MAX_HOLD_OFF);
            self.probing = false;
        }
        if self.passes > 1 {
            self.passes -= 1;
        }
        self.on_time_streak = 0;
    }

    fn on_time(&mut self) {
        self.on_time_streak = self.on_time_streak.saturating_add(1);
        if self.probing && self.on_time_streak >= BASE_HOLD_OFF {
            // The added pass held, so there may be room for more.
            self.probing = false;
            self.hold_off = BASE_HOLD_OFF;
        }
        if self.on_time_streak >= self.hold_off && self.passes < self.max_passes {
            self.passes += 1;
            self.on_time_streak = 0;
            self.probing = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PassBudget;

    const HZ_60: f64 = 16.7;

    fn run(budget: &mut PassBudget, frames: usize, delta: f64) -> u32 {
        let mut passes = 0;
        for _ in 0..frames {
            passes = budget.next(delta);
        }
        passes
    }

    /// Ten seconds of on-time 60 Hz frames used to leave the budget where it
    /// started, because 16.7 ms was neither fast nor slow.
    #[test]
    fn on_time_frames_of_a_60_hz_display_grow_the_budget_to_its_ceiling() {
        let mut budget = PassBudget::new(4, 24);
        assert_eq!(run(&mut budget, 29, HZ_60), 4);
        assert_eq!(run(&mut budget, 1, HZ_60), 5);
        assert_eq!(run(&mut budget, 570, HZ_60), 24);
        assert_eq!(run(&mut budget, 600, HZ_60), 24);
    }

    #[test]
    fn faster_displays_still_grow() {
        let mut budget = PassBudget::new(4, 24);
        assert!(run(&mut budget, 600, 8.3) > 4);
        let mut budget = PassBudget::new(4, 24);
        assert!(run(&mut budget, 600, 6.9) > 4);
    }

    #[test]
    fn missed_refresh_after_adding_a_pass_removes_it_and_delays_the_next_attempt() {
        let mut budget = PassBudget::new(4, 24);
        assert_eq!(run(&mut budget, 45, HZ_60), 5);
        assert_eq!(budget.next(2.0 * HZ_60), 4);
        // The base wait would add a pass after 30 frames; the failed attempt doubled it.
        assert_eq!(run(&mut budget, 59, HZ_60), 4);
        assert_eq!(run(&mut budget, 1, HZ_60), 5);
        // That attempt held, so growth returns to the base wait.
        assert_eq!(run(&mut budget, 30, HZ_60), 6);
    }

    #[test]
    fn hiccup_at_a_settled_budget_costs_one_pass_for_one_base_wait() {
        let mut budget = PassBudget::new(24, 24);
        run(&mut budget, 100, HZ_60);
        assert_eq!(budget.next(2.0 * HZ_60), 23);
        assert_eq!(run(&mut budget, 29, HZ_60), 23);
        assert_eq!(run(&mut budget, 1, HZ_60), 24);
    }

    #[test]
    fn returning_from_a_hidden_tab_costs_nothing() {
        let mut budget = PassBudget::new(4, 24);
        assert_eq!(run(&mut budget, 45, HZ_60), 5);
        assert_eq!(budget.next(5000.0), 5);
        // The on-time streak carries on: 15 frames before the gap, 15 after.
        assert_eq!(run(&mut budget, 14, HZ_60), 5);
        assert_eq!(run(&mut budget, 1, HZ_60), 6);
    }

    #[test]
    fn unusable_gaps_change_nothing() {
        let mut budget = PassBudget::new(4, 24);
        run(&mut budget, 45, HZ_60);
        let before = budget.clone();
        for gap in [0.0, -3.0, f64::NAN] {
            assert_eq!(budget.next(gap), 5);
            assert_eq!(budget, before, "{gap}");
        }
    }

    /// A renderer too slow for even a quarter-second frame must not keep its
    /// starting budget because every gap looks like a hidden tab.
    #[test]
    fn frames_that_stay_very_slow_shed_passes() {
        let mut budget = PassBudget::new(4, 24);
        assert_eq!(budget.next(400.0), 4);
        assert_eq!(budget.next(400.0), 3);
        assert_eq!(budget.next(f64::INFINITY), 2);
        assert_eq!(budget.next(400.0), 1);
        assert_eq!(budget.next(400.0), 1);
        // Once frames are short again the budget grows as usual.
        assert_eq!(run(&mut budget, 30, HZ_60), 2);
    }

    #[test]
    fn never_drops_below_one_pass() {
        let mut budget = PassBudget::new(2, 24);
        assert_eq!(run(&mut budget, 50, 4.0 * HZ_60), 1);
    }

    /// One stray short gap must not make the 60 Hz frames after it look late.
    #[test]
    fn single_short_gap_does_not_shrink_the_display_estimate() {
        let mut budget = PassBudget::new(4, 24);
        assert_eq!(run(&mut budget, 45, HZ_60), 5);
        assert_eq!(budget.next(5.0), 5);
        assert_eq!(run(&mut budget, 40, HZ_60), 6);
        // Two short gaps close together are a faster display: 60 Hz gaps are
        // then missed refreshes.
        assert_eq!(budget.next(8.3), 6);
        assert_eq!(budget.next(8.3), 6);
        assert_eq!(budget.next(HZ_60), 5);
    }

    /// A renderer that holds a refresh up to nine passes and misses one
    /// beyond that: the budget finds nine and then tries a tenth less and
    /// less often.
    #[test]
    fn settles_just_under_the_limit_with_rare_attempts() {
        let mut budget = PassBudget::new(4, 24);
        let mut passes = 4;
        let mut late_frames = 0;
        for _ in 0..6000 {
            let gap = if passes > 9 { 2.0 * HZ_60 } else { HZ_60 };
            if passes > 9 {
                late_frames += 1;
            }
            passes = budget.next(gap);
        }
        assert_eq!(passes, 9);
        assert!((5..20).contains(&late_frames), "{late_frames}");
    }

    /// Every gap on a 30 Hz display looks late against the assumed 60 Hz
    /// until the estimate has drifted up to it; after that the budget grows.
    #[test]
    fn slower_display_is_learned_and_then_grows() {
        let mut budget = PassBudget::new(4, 24);
        assert_eq!(run(&mut budget, 100, 33.4), 1);
        assert!(run(&mut budget, 1000, 33.4) > 4);
    }
}
