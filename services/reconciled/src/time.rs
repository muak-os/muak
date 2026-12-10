//! Boot-clock sources for the driver and the resource API.

use core::time::Duration;
use std::time::Instant;

use reconcile_api::transport::Now;
use reconcile_core::meta::Timestamp;
use reconcile_runtime::clock::Clock;
use rustix::time::{ClockId, clock_gettime};

/// Clock backed by the system boot clock.
pub struct SystemClock;

impl SystemClock {
    /// Creates the clock.
    #[must_use = "the clock must be passed to the driver"]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn timestamp(&self) -> Timestamp {
        timestamp()
    }
}

/// Timestamp source backed by the system boot clock.
pub struct SystemNow;

impl SystemNow {
    /// Creates the source.
    #[must_use = "the source must be passed to the API"]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for SystemNow {
    fn default() -> Self {
        Self::new()
    }
}

impl Now for SystemNow {
    fn timestamp(&self) -> Timestamp {
        timestamp()
    }
}

fn timestamp() -> Timestamp {
    let time = clock_gettime(ClockId::Boottime);
    let seconds = u64::try_from(time.tv_sec).unwrap_or(u64::MAX);
    let nanos = u64::try_from(time.tv_nsec).unwrap_or(0);
    let sub_millis = Duration::from_nanos(nanos).as_millis();
    let millis = seconds
        .saturating_mul(1000)
        .saturating_add(u64::try_from(sub_millis).unwrap_or(u64::MAX));

    Timestamp::new(millis)
}
