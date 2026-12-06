//! Next-mark arithmetic for jobs that run once per UTC day.

use anyhow::{Result, anyhow};
use jiff::{SignedDuration, Timestamp};
use tracing::error;

use crate::util::time::utc::{from_utc_datetime, to_utc_datetime};

/// The first instant strictly after `now` at the given UTC time of day.
///
/// For example, 2 h, 15 min, and 30 s give 02:15:30 UTC, today if that is still
/// ahead and tomorrow otherwise. Offsets outside a clock reading are rejected.
pub fn next_scheduled_day_mark(
    now: Timestamp,
    hour_offset: u32,
    minute_offset: u32,
    second_offset: u32,
) -> Result<Timestamp> {
    if hour_offset > 23 || minute_offset > 59 || second_offset > 59 {
        error!(
            hour_offset,
            minute_offset, second_offset, "Bad schedule time: hour/minute/second out of range"
        );
        return Err(anyhow!("Invalid offset for daily schedule"));
    }
    let truncated_to_day = match from_utc_datetime(
        to_utc_datetime(now)
            .date()
            .to_datetime(jiff::civil::Time::midnight()),
    ) {
        Ok(truncated_to_day) => truncated_to_day,
        Err(e) => {
            error!(now = %now, error = %e, "Failed to truncate to start-of-day for scheduling");
            return Err(anyhow!("Failed to truncate to start-of-day for scheduling"));
        }
    };
    let mut target_time = truncated_to_day
        + SignedDuration::from_hours(i64::from(hour_offset))
        + SignedDuration::from_mins(i64::from(minute_offset))
        + SignedDuration::from_secs(i64::from(second_offset));
    // A mark at or before `now` has passed, so the job waits for tomorrow.
    if target_time <= now {
        target_time += SignedDuration::from_hours(24);
    }
    Ok(target_time)
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use jiff::Timestamp;

    use super::next_scheduled_day_mark;

    #[test]
    fn mark_is_strictly_after_now_at_day_boundaries() -> Result<(), Box<dyn Error>> {
        for (now, (hours, minutes, seconds), expected) in [
            (
                "2026-03-01T06:29:59.999Z",
                (6, 30, 0),
                "2026-03-01T06:30:00Z",
            ),
            ("2026-03-01T06:30:00Z", (6, 30, 0), "2026-03-02T06:30:00Z"),
            ("2026-03-01T00:00:00Z", (0, 0, 0), "2026-03-02T00:00:00Z"),
            ("2026-03-01T23:59:59Z", (23, 59, 59), "2026-03-02T23:59:59Z"),
            // Rolls over a leap day, a month, and a year.
            ("2028-02-28T07:00:00Z", (6, 30, 0), "2028-02-29T06:30:00Z"),
            ("2026-12-31T07:00:00Z", (6, 30, 0), "2027-01-01T06:30:00Z"),
        ] {
            let mark = next_scheduled_day_mark(now.parse::<Timestamp>()?, hours, minutes, seconds)?;
            assert_eq!(mark, expected.parse::<Timestamp>()?, "from {now}");
        }
        Ok(())
    }

    #[test]
    fn offsets_outside_a_clock_reading_are_rejected() -> Result<(), Box<dyn Error>> {
        let now = "2026-03-01T00:00:00Z".parse::<Timestamp>()?;
        for (hours, minutes, seconds) in [(24, 0, 0), (0, 60, 0), (0, 0, 60)] {
            assert!(next_scheduled_day_mark(now, hours, minutes, seconds).is_err());
        }
        Ok(())
    }
}
