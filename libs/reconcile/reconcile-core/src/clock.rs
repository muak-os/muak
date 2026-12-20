//! System clock helpers producing epoch-millisecond timestamps.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::meta::Timestamp;

/// Returns the current time as a resource timestamp, clamped to zero before the epoch.
#[must_use = "the timestamp must be stored or used"]
pub fn unix_now() -> Timestamp {
    Timestamp::new(epoch_ms(SystemTime::now()))
}

/// Converts a system time to Unix epoch milliseconds, clamping pre-epoch times to zero.
#[must_use = "the timestamp must be stored or used"]
pub fn epoch_ms(time: SystemTime) -> u64 {
    let millis = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis());
    u64::try_from(millis).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::time::UNIX_EPOCH;

    use super::epoch_ms;

    #[test]
    fn converts_system_time_to_epoch_milliseconds() {
        // ARRANGE
        let after = UNIX_EPOCH + Duration::from_millis(1234);
        let before = UNIX_EPOCH - Duration::from_millis(1);

        // ACT
        let positive = epoch_ms(after);
        let negative = epoch_ms(before);

        // ASSERT
        assert_eq!(positive, 1234);
        assert_eq!(negative, 0);
    }
}
