//! Injectable clock and sleep abstraction for runtime loops.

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
