//! Next-mark arithmetic for jobs that run once per hour.

use anyhow::{Result, anyhow};
use jiff::{SignedDuration, Timestamp};
use tracing::error;

use crate::util::time::utc::{from_utc_datetime, to_utc_datetime};

/// The first instant strictly after `now` that lies `minute_offset` plus
/// `second_offset` past a whole UTC hour.
///
/// For example, offsets of 15 min and 30 s give XX:15:30 of each hour.
pub fn next_scheduled_hour_mark(
    now: Timestamp,
    minute_offset: u32,
    second_offset: u32,
) -> Result<Timestamp> {
    let truncated_to_hour = match to_utc_datetime(now)
        .with()
        .minute(0)
        .second(0)
        .subsec_nanosecond(0)
        .build()
        .and_then(from_utc_datetime)
    {
        Ok(truncated_to_hour) => truncated_to_hour,
        Err(e) => {
            error!(now = %now, error = %e, "Could not truncate to hour");
            return Err(anyhow!("Could not truncate to hour"));
        }
    };
    let mut target_time = truncated_to_hour
        + SignedDuration::from_mins(i64::from(minute_offset))
        + SignedDuration::from_secs(i64::from(second_offset));
    // A mark at or before `now` has passed, so the job waits for the next hour.
    if target_time <= now {
        target_time += SignedDuration::from_hours(1);
    }
    Ok(target_time)
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use jiff::Timestamp;

    use super::next_scheduled_hour_mark;

    #[test]
    fn mark_is_strictly_after_now_at_hour_boundaries() -> Result<(), Box<dyn Error>> {
        for (now, minutes, seconds, expected) in [
            ("2026-03-01T12:29:59.999Z", 30, 0, "2026-03-01T12:30:00Z"),
            ("2026-03-01T12:30:00Z", 30, 0, "2026-03-01T13:30:00Z"),
            ("2026-03-01T12:00:00Z", 0, 0, "2026-03-01T13:00:00Z"),
            ("2026-03-01T12:15:29Z", 15, 30, "2026-03-01T12:15:30Z"),
            // Rolls over the day and the year.
            ("2026-12-31T23:50:00Z", 45, 0, "2027-01-01T00:45:00Z"),
        ] {
            let mark = next_scheduled_hour_mark(now.parse::<Timestamp>()?, minutes, seconds)?;
            assert_eq!(mark, expected.parse::<Timestamp>()?, "from {now}");
        }
        Ok(())
    }
}
