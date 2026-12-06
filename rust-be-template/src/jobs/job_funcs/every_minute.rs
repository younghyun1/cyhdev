//! Next-mark arithmetic for jobs that run once per minute.

use anyhow::{Result, anyhow};
use jiff::{SignedDuration, Timestamp};
use tracing::error;

use crate::util::time::utc::{from_utc_datetime, to_utc_datetime};

/// The first instant strictly after `now` that lies `second_offset` plus
/// `millisecond_offset` past a whole UTC minute.
///
/// For example, offsets of 30 s and 500 ms give XX:YY:30.500 of each minute.
pub fn next_scheduled_minute_mark(
    now: Timestamp,
    second_offset: u32,
    millisecond_offset: u32,
) -> Result<Timestamp> {
    let truncated_to_minute = match to_utc_datetime(now)
        .with()
        .second(0)
        .subsec_nanosecond(0)
        .build()
        .and_then(from_utc_datetime)
    {
        Ok(truncated_to_minute) => truncated_to_minute,
        Err(e) => {
            error!(now = %now, error = %e, "Could not truncate to minute");
            return Err(anyhow!("Could not truncate to minute"));
        }
    };
    let mut target_time = truncated_to_minute
        + SignedDuration::from_secs(i64::from(second_offset))
        + SignedDuration::from_millis(i64::from(millisecond_offset));
    // A mark at or before `now` has passed, so the job waits for the next minute.
    if target_time <= now {
        target_time += SignedDuration::from_mins(1);
    }
    Ok(target_time)
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use jiff::Timestamp;

    use super::next_scheduled_minute_mark;

    #[test]
    fn mark_is_strictly_after_now_at_minute_boundaries() -> Result<(), Box<dyn Error>> {
        for (now, seconds, millis, expected) in [
            ("2026-03-01T12:00:00Z", 0, 0, "2026-03-01T12:01:00Z"),
            ("2026-03-01T12:00:59.999Z", 0, 0, "2026-03-01T12:01:00Z"),
            (
                "2026-03-01T12:00:30.499Z",
                30,
                500,
                "2026-03-01T12:00:30.5Z",
            ),
            ("2026-03-01T12:00:30.5Z", 30, 500, "2026-03-01T12:01:30.5Z"),
            ("2026-03-01T12:00:45Z", 20, 0, "2026-03-01T12:01:20Z"),
            // Rolls over the hour and the day.
            ("2026-02-28T23:59:50Z", 40, 0, "2026-03-01T00:00:40Z"),
        ] {
            let mark = next_scheduled_minute_mark(now.parse::<Timestamp>()?, seconds, millis)?;
            assert_eq!(mark, expected.parse::<Timestamp>()?, "from {now}");
        }
        Ok(())
    }
}
