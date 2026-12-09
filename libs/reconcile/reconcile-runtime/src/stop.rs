//! Cooperative shutdown signal.

use core::sync::atomic::{AtomicBool, Ordering};

/// Shutdown signal polled by the driver loop.
pub trait Stop {
    /// Returns whether shutdown has been requested.
    fn stopped(&self) -> bool;
}

impl Stop for AtomicBool {
    fn stopped(&self) -> bool {
        self.load(Ordering::Relaxed)
    }
}
