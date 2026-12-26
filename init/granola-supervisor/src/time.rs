//! Monotonic time in milliseconds.

use core::time::Duration;

/// Monotonic supervisor time measured in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time(u64);

impl Time {
    /// Zero elapsed monotonic time.
    pub const ZERO: Self = Self(0);

    /// Creates a timestamp from milliseconds since the monotonic origin.
    #[must_use = "the constructed time is the input to state transitions"]
    pub const fn from_millis(millis: u64) -> Self {
        Self(millis)
    }

    /// Returns milliseconds since the monotonic origin.
    #[must_use = "callers need the numeric value to compare or report time"]
    pub const fn as_millis(self) -> u64 {
        self.0
    }

    /// Adds a duration, returning `None` when the millisecond value overflows.
    #[must_use = "the caller must handle an overflowing deadline"]
    pub fn checked_add(self, duration: Duration) -> Option<Self> {
        let millis = u64::try_from(duration.as_millis()).ok()?;
        self.0.checked_add(millis).map(Self)
    }

    /// Adds a duration, saturating at the maximum representable time.
    #[must_use = "the saturated deadline is the input to state transitions"]
    pub fn saturating_add(self, duration: Duration) -> Self {
        let millis = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        Self(self.0.saturating_add(millis))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_and_roundtrip_millis() {
        // ARRANGE
        let millis = 42_u64;

        // ACT
        let time = Time::from_millis(millis);

        // ASSERT
        assert_eq!(Time::ZERO.as_millis(), 0);
        assert_eq!(time.as_millis(), millis);
    }

    #[test]
    fn checked_add_returns_deadline() {
        // ARRANGE
        let start = Time::from_millis(1_000);
        let delay = Duration::from_millis(250);

        // ACT
        let deadline = start.checked_add(delay);

        // ASSERT
        assert_eq!(deadline, Some(Time::from_millis(1_250)));
    }

    #[test]
    fn checked_add_returns_none_on_overflow() {
        // ARRANGE
        let start = Time::from_millis(u64::MAX);
        let delay = Duration::from_millis(1);

        // ACT
        let deadline = start.checked_add(delay);

        // ASSERT
        assert_eq!(deadline, None);
    }

    #[test]
    fn checked_add_rejects_duration_beyond_millis_range() {
        // ARRANGE
        let start = Time::ZERO;
        let delay = Duration::from_secs(u64::MAX);

        // ACT
        let deadline = start.checked_add(delay);

        // ASSERT
        assert_eq!(deadline, None);
    }

    #[test]
    fn saturating_add_clamps_at_maximum() {
        // ARRANGE
        let start = Time::from_millis(u64::MAX - 5);
        let delay = Duration::from_millis(10);

        // ACT
        let deadline = start.saturating_add(delay);

        // ASSERT
        assert_eq!(deadline, Time::from_millis(u64::MAX));
    }

    #[test]
    fn saturating_add_handles_duration_beyond_millis_range() {
        // ARRANGE
        let start = Time::from_millis(7);
        let delay = Duration::from_secs(u64::MAX);

        // ACT
        let deadline = start.saturating_add(delay);

        // ASSERT
        assert_eq!(deadline, Time::from_millis(u64::MAX));
    }
}
