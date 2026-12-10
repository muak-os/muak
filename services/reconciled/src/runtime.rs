//! No-op runtime services for the first slice.

use std::time::Instant;

use reconcile_core::registry::Registry;
use reconcile_runtime::audit::{JournalEntry, JournalSink};
use reconcile_runtime::effects::{AnyEffect, EffectResult, Executor};
use reconcile_runtime::engine::ControllerRuntime;
use reconcile_runtime::observer::{ObservationBatch, Observer};
use reconcile_store::store::Store;

/// Executor that reports every effect as successful.
pub struct NoopExecutor;

impl Executor for NoopExecutor {
    fn execute(&mut self, _effect: &dyn AnyEffect) -> EffectResult {
        EffectResult::Succeeded
    }
}

/// Observer that never observes anything.
pub struct NoopObserver;

impl Observer for NoopObserver {
    fn next_wake(&self, _now: Instant) -> Option<Instant> {
        None
    }

    fn observe(&mut self, _now: Instant) -> ObservationBatch {
        ObservationBatch::default()
    }
}

struct NoopJournal;

impl JournalSink for NoopJournal {
    fn record(&mut self, _entry: JournalEntry<'_>) {}
}

/// Builds a runtime with no-op effects, observations and journal.
///
/// The client-visible journal is the transport journal, written by controllers
/// through the resource API. No in-process controller is registered in this
/// slice, so the runtime sink discards entries. A future in-process controller
/// must forward its entries to the transport journal.
#[must_use = "the runtime must be driven"]
pub fn build(store: Box<dyn Store>, registry: Registry) -> ControllerRuntime {
    ControllerRuntime::new(
        store,
        registry,
        Box::new(NoopExecutor),
        Box::new(NoopObserver),
        Box::new(NoopJournal),
    )
}
