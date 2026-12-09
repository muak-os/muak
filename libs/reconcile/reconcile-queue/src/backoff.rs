//! Delay strategies for rate limited requeues.

use core::time::Duration;

/// Maps a retry attempt to the delay before the next try.
pub trait Backoff {
    /// Returns the delay for the given zero-based attempt.
    fn next_delay(&self, attempt: u32) -> Duration;
}

/// Exponential backoff without jitter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exponential {
    base: Duration,
    cap: Duration,
}

impl Exponential {
    /// Builds an exponential backoff from a base delay and a cap.
    #[must_use = "the backoff must be stored or used"]
    pub const fn new(base: Duration, cap: Duration) -> Self {
        Self { base, cap }
    }
}

impl Default for Exponential {
    fn default() -> Self {
        Self::new(Duration::from_millis(5), Duration::from_secs(1_000))
    }
}

impl Backoff for Exponential {
    fn next_delay(&self, attempt: u32) -> Duration {
        let factor = 2_u32.checked_pow(attempt).unwrap_or(u32::MAX);
        self.base.saturating_mul(factor).min(self.cap)
    }
}
