//! Controller handles and the context one reconcile run receives.

use std::time::Instant;

use reconcile_core::key::Key;
use reconcile_core::meta::Timestamp;
use reconcile_store::store::Store;

use crate::audit::JournalSink;
use crate::definitions::ControllerDefinition;
use crate::effects::Executor;
use crate::observer::Observer;
use crate::outcome::{ReconcileError, ReconcileReport};

/// One controller as seen by the runtime.
pub trait ControllerHandle: Send {
    /// Returns the static definition of this controller.
    fn definition(&self) -> &ControllerDefinition;

    /// Returns the next instant the controller wants to run, if any.
    fn next_wake(&self, now: Instant) -> Option<Instant>;

    /// Reconciles the resource under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`ReconcileError`] when the run cannot complete.
    fn reconcile(
        &mut self,
        ctx: &mut ReconcileContext<'_>,
        key: &Key,
    ) -> Result<ReconcileReport, ReconcileError>;
}

/// World access handed to one reconcile run.
pub struct ReconcileContext<'a> {
    /// Store the controller reads and writes.
    pub store: &'a mut dyn Store,
    /// Executor that runs effects.
    pub executor: &'a mut dyn Executor,
    /// Observer that reads the outside world.
    pub observer: &'a mut dyn Observer,
    /// Journal the controller records into.
    pub journal: &'a mut dyn JournalSink,
    /// Instant the run started.
    pub now: Instant,
    /// Timestamp the store writes use.
    pub timestamp: Timestamp,
}
