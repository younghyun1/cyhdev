//! Next-mark arithmetic for jobs that run once per second.

use anyhow::{Result, anyhow};
use jiff::{SignedDuration, Timestamp};
use tracing::error;

use crate::util::time::utc::{from_utc_datetime, to_utc_datetime};

/// The first instant strictly after `now` that lies `millisecond_offset` plus
/// `microsecond_offset` past a whole UTC second.
///
/// For example, offsets of 300 ms and 500 us give 0.300500 s past each second.
pub fn next_scheduled_second_mark(
    now: Timestamp,
    millisecond_offset: u32,
    microsecond_offset: u32,
) -> Result<Timestamp> {
    let truncated_to_second = match to_utc_datetime(now)
        .with()
        .subsec_nanosecond(0)
        .build()
        .and_then(from_utc_datetime)
    {
        Ok(truncated_to_second) => truncated_to_second,
        Err(e) => {
            error!(now = %now, error = %e, "Could not truncate to second boundary");
            return Err(anyhow!("Could not truncate to second boundary"));
        }
    };
    let offset_micros = (i64::from(millisecond_offset) * 1_000) + i64::from(microsecond_offset);
    let mut target_time = truncated_to_second + SignedDuration::from_micros(offset_micros);
    // A mark at or before `now` has passed, so the job waits for the next second.
    if target_time <= now {
        target_time += SignedDuration::from_secs(1);
    }
    Ok(target_time)
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use jiff::Timestamp;

    use super::next_scheduled_second_mark;

    #[test]
    fn mark_is_strictly_after_now_at_second_boundaries() -> Result<(), Box<dyn Error>> {
        for (now, millis, micros, expected) in [
            // Exactly on the mark: the next second, never the same instant.
            ("2026-03-01T00:00:10Z", 0, 0, "2026-03-01T00:00:11Z"),
            (
                "2026-03-01T00:00:10.999999999Z",
                0,
                0,
                "2026-03-01T00:00:11Z",
            ),
            // Offset still ahead within this second.
            (
                "2026-03-01T00:00:10.499999Z",
                500,
                0,
                "2026-03-01T00:00:10.5Z",
            ),
            ("2026-03-01T00:00:10.5Z", 500, 0, "2026-03-01T00:00:11.5Z"),
            (
                "2026-03-01T00:00:10.3Z",
                300,
                500,
                "2026-03-01T00:00:10.3005Z",
            ),
            // Rolls over the minute, hour, day, and year.
            ("2026-12-31T23:59:59.75Z", 500, 0, "2027-01-01T00:00:00.5Z"),
        ] {
            let mark = next_scheduled_second_mark(now.parse::<Timestamp>()?, millis, micros)?;
            assert_eq!(mark, expected.parse::<Timestamp>()?, "from {now}");
        }
        Ok(())
    }
}
