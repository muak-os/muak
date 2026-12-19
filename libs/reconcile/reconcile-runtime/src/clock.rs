//! Injectable clock and sleep abstraction plus deterministic backoff math.

use core::future::Future;
use core::time::Duration;

/// Injectable millisecond clock and sleep source for runtime loops.
pub trait Timer: Clone + Send + 'static {
    /// Returns the current time in milliseconds.
    fn now_ms(&self) -> u64;

    /// Sleeps for `delay_ms` milliseconds.
    fn sleep_ms(&mut self, delay_ms: u64) -> impl Future<Output = ()> + Send;
}

/// Production timer backed by Tokio's clock.
#[derive(Clone, Debug)]
pub struct TokioTimer {
    start: tokio::time::Instant,
}

impl TokioTimer {
    /// Starts a monotonic timer from the current instant.
    #[must_use = "creates a timer"]
    pub fn new() -> Self {
        Self {
            start: tokio::time::Instant::now(),
        }
    }
}

impl Default for TokioTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl Timer for TokioTimer {
    fn now_ms(&self) -> u64 {
        let elapsed = self.start.elapsed().as_millis();

        u64::try_from(elapsed).unwrap_or(u64::MAX)
    }

    async fn sleep_ms(&mut self, delay_ms: u64) {
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
    }
}

/// Computes the capped exponential backoff delay for an attempt index.
pub(crate) fn backoff_ms(base_ms: u64, max_ms: u64, attempt: u32) -> u64 {
    let shift = attempt.min(63);
    let factor = 1_u64.checked_shl(shift).unwrap_or(u64::MAX);

    base_ms.saturating_mul(factor).min(max_ms)
}

#[cfg(test)]
mod tests {
    use super::backoff_ms;

    #[test]
    fn backoff_grows_and_caps() {
        // ARRANGE
        let base = 100;
        let max = 350;

        // ACT
        let delays: Vec<u64> = (0..5)
            .map(|attempt| backoff_ms(base, max, attempt))
            .collect();

        // ASSERT
        assert_eq!(delays, vec![100, 200, 350, 350, 350]);
    }

    #[test]
    fn backoff_saturates_at_edge_values() {
        // ARRANGE
        let base = u64::MAX;
        let max = u64::MAX;

        // ACT
        let first = backoff_ms(base, max, 0);
        let late = backoff_ms(base, max, u32::MAX);
        let zero = backoff_ms(0, max, 10);

        // ASSERT
        assert_eq!(first, u64::MAX);
        assert_eq!(late, u64::MAX);
        assert_eq!(zero, 0);
    }
}
