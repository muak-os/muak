//! Reconcile outcomes, reports and errors.

use core::fmt;
use core::time::Duration;
use std::time::Instant;

use reconcile_core::text::Reason;

use crate::effects::EffectSummary;
use crate::stages::ActionSummary;

/// What a reconcile step wants the runtime to do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The resource is up to date.
    Done,
    /// Requeue the key after `after`.
    Requeue {
        /// Delay before the next reconcile.
        after: Duration,
    },
    /// Retry the key with the given class.
    Retry {
        /// Retry class that selects the queue behavior.
        class: RetryClass,
    },
    /// Stop reconciling the resource with `reason`.
    Terminal {
        /// Reason the resource is terminal.
        reason: Reason,
    },
    /// Wait until `until` before reconciling again.
    Blocked {
        /// Instant the resource becomes reconcilable.
        until: Instant,
        /// Reason the resource is blocked.
        reason: Reason,
    },
}

/// How a failed reconcile should be retried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryClass {
    /// Retry with rate limiting.
    Transient,
    /// Do not retry.
    Permanent,
}

/// Result of one reconcile run.
#[derive(Clone, Debug)]
pub struct ReconcileReport {
    /// Outcome of the run.
    pub outcome: Outcome,
    /// Actions applied by the run.
    pub actions: Vec<ActionSummary>,
    /// Effects requested by the run.
    pub effects: Vec<EffectSummary>,
}

impl ReconcileReport {
    /// Builds a report with empty action and effect summaries.
    #[must_use = "the report must be returned to the runtime"]
    pub const fn new(outcome: Outcome) -> Self {
        Self {
            outcome,
            actions: Vec::new(),
            effects: Vec::new(),
        }
    }
}

impl From<Outcome> for ReconcileReport {
    fn from(outcome: Outcome) -> Self {
        Self::new(outcome)
    }
}

/// Failure that aborts one reconcile run.
///
/// Terminal; return `Ok(Outcome::Retry)` for retryable failures such as store
/// conflicts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReconcileError {
    /// Reason the run failed.
    pub reason: Reason,
}

impl ReconcileError {
    /// Builds an error from a reason.
    #[must_use = "the error must be returned to the caller"]
    pub const fn new(reason: Reason) -> Self {
        Self { reason }
    }
}

impl fmt::Display for ReconcileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason.as_str())
    }
}

impl core::error::Error for ReconcileError {}
