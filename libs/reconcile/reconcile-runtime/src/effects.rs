//! Effects a machine requests and the executor contract.

use reconcile_core::text::Reason;

use crate::outcome::RetryClass;

/// Effect that can describe itself for the journal.
pub trait AnyEffect {
    /// Returns the journal summary of the effect.
    fn summary(&self) -> EffectSummary;
}

/// Journal summary of an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectSummary {
    /// Kind of the effect.
    pub kind: &'static str,
}

/// Result of executing an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectResult {
    /// The effect completed successfully.
    Succeeded,
    /// The effect failed with `reason`.
    ///
    /// `class` is the retry class the executor assigns to the failure.
    Failed {
        /// Failure reason.
        reason: Reason,
        /// Retry class that selects the queue behavior.
        class: RetryClass,
    },
}

/// Executes effects on behalf of the runtime.
pub trait Executor: Send {
    /// Executes `effect` and returns its result.
    fn execute(&mut self, effect: &dyn AnyEffect) -> EffectResult;
}
