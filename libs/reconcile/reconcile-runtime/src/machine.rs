//! The state machine contract the controller runtime drives.

use std::time::Instant;

use reconcile_core::spec::{Spec, Status};

use crate::audit::JournalSink;
use crate::effects::AnyEffect;
use crate::outcome::Outcome;
use crate::stages::StepBuffer;

/// One controller's reconciliation state machine.
pub trait Machine {
    /// Effect the machine can request.
    type Effect: AnyEffect;
    /// Error returned when a step fails.
    type Error;
    /// Input of a single step.
    type Input<'a>;
    /// Desired spec type.
    type Spec: Spec;
    /// Observed status type.
    type Status: Status;

    /// Returns the next instant the machine wants to run, if any.
    fn next_wake(&self, now: Instant) -> Option<Instant>;

    /// Runs one reconciliation step.
    ///
    /// # Errors
    ///
    /// Returns [`Self::Error`] when the step cannot complete.
    fn step(
        &mut self,
        now: Instant,
        input: Self::Input<'_>,
        out: &mut StepBuffer<Self::Spec, Self::Status, Self::Effect>,
        journal: &mut impl JournalSink,
    ) -> Result<Outcome, Self::Error>;
}
