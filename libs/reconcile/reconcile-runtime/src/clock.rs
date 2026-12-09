//! Time source injected into the driver loop.

use core::time::Duration;
use std::time::Instant;

use reconcile_core::meta::Timestamp;

/// Time source the driver reads instead of the wall clock.
pub trait Clock {
    /// Returns the current monotonic instant.
    fn now(&self) -> Instant;

    /// Sleeps for `duration`.
    fn sleep(&self, duration: Duration);

    /// Returns the current timestamp in milliseconds since boot.
    fn timestamp(&self) -> Timestamp;
}
