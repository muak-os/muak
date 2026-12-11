//! Driver loop that syncs, ticks and drains the controller runtime.

use core::time::Duration;
use std::time::Instant;

use super::ControllerRuntime;
use super::errors::DriverError;
use crate::clock::Clock;
use crate::stop::Stop;

const MAX_IDLE_SLEEP: Duration = Duration::from_millis(100);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// Library loop that owns the runtime for the lifetime of the process.
pub struct Driver {
    runtime: ControllerRuntime,
}

impl Driver {
    /// Wraps a runtime in a driver.
    #[must_use = "the driver must be run"]
    pub const fn new(runtime: ControllerRuntime) -> Self {
        Self { runtime }
    }

    /// Waits for every controller watch to sync.
    ///
    /// # Errors
    ///
    /// Propagates [`DriverError`] from the runtime sync gate.
    pub fn sync(&mut self, clock: &dyn Clock) -> Result<(), DriverError> {
        self.runtime.sync(clock)
    }

    /// Runs one runtime tick.
    ///
    /// # Errors
    ///
    /// Propagates [`DriverError`] from the runtime tick.
    pub fn tick(&mut self, clock: &dyn Clock) -> Result<bool, DriverError> {
        self.runtime.tick(clock)
    }

    /// Runs until `stop` fires, then drains the runtime.
    ///
    /// # Errors
    ///
    /// Propagates [`DriverError`] from sync, tick or shutdown.
    pub fn run(&mut self, clock: &dyn Clock, stop: &dyn Stop) -> Result<(), DriverError> {
        let failure = self
            .sync(clock)
            .err()
            .or_else(|| self.run_until_stopped(clock, stop));

        let deadline = clock
            .now()
            .checked_add(SHUTDOWN_GRACE)
            .unwrap_or_else(|| clock.now());
        let shutdown = self.shutdown(clock, deadline);

        match failure {
            Some(error) => Err(error),
            None => shutdown,
        }
    }

    /// Drains the runtime before `deadline`.
    ///
    /// # Errors
    ///
    /// Propagates [`DriverError`] from the runtime shutdown.
    pub fn shutdown(&mut self, clock: &dyn Clock, deadline: Instant) -> Result<(), DriverError> {
        self.runtime.shutdown(clock, deadline)
    }

    /// Returns the wrapped runtime.
    #[must_use = "the runtime must be inspected or used"]
    pub const fn runtime(&self) -> &ControllerRuntime {
        &self.runtime
    }

    fn run_until_stopped(&mut self, clock: &dyn Clock, stop: &dyn Stop) -> Option<DriverError> {
        while !stop.stopped() && !self.runtime.is_shutdown() {
            match self.tick(clock) {
                Ok(worked) => self.idle(clock, worked),
                Err(error) => return Some(error),
            }
        }

        None
    }

    fn idle(&self, clock: &dyn Clock, worked: bool) {
        if worked {
            return;
        }
        let now = clock.now();
        let limit = now.checked_add(MAX_IDLE_SLEEP).unwrap_or(now);
        let wake = self.runtime.next_wake(now).unwrap_or(limit).min(limit);
        clock.sleep(wake.saturating_duration_since(now));
    }
}
