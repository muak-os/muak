//! Reconcile interval and discovery retry deadlines.

use std::time::Instant;

/// Deadlines and counters that drive reconciliation and retries.
#[derive(Debug, Default)]
pub(crate) struct Timers {
    pub(crate) reconcile_at: Option<Instant>,
    pub(crate) retry_at: Option<Instant>,
    pub(crate) retry_attempts: u32,
}

impl Timers {
    /// Clears every deadline and the retry counter.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}
