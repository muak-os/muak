//! One reconcile run with panic isolation and journal recording.

use core::panic::AssertUnwindSafe;
use std::panic::catch_unwind;

use reconcile_core::key::Key;
use reconcile_core::meta::Generation;
use reconcile_core::text::Reason;
use reconcile_store::store::Store;

use crate::audit::{JournalEntry, JournalSink, ReconcileId};
use crate::clock::Clock;
use crate::effects::Executor;
use crate::handles::{ControllerHandle, ReconcileContext};
use crate::observer::Observer;
use crate::outcome::{Outcome, ReconcileReport};

// World services one reconcile run can touch.
pub(super) struct Services<'a> {
    pub(super) store: &'a mut dyn Store,
    pub(super) executor: &'a mut dyn Executor,
    pub(super) observer: &'a mut dyn Observer,
    pub(super) journal: &'a mut dyn JournalSink,
}

pub(super) fn one(
    services: Services<'_>,
    controller: &mut Box<dyn ControllerHandle>,
    key: &Key,
    reconcile_id: ReconcileId,
    clock: &dyn Clock,
) -> Outcome {
    let Services {
        store,
        executor,
        observer,
        journal,
    } = services;
    let started = clock.now();
    let before: (Generation, Generation) = store
        .get(key)
        .ok()
        .flatten()
        .map_or_default(|view| (view.meta().generation, view.meta().observed_generation));
    let definition = *controller.definition();

    let result = {
        let mut context = ReconcileContext {
            store: &mut *store,
            executor: &mut *executor,
            observer: &mut *observer,
            journal: &mut *journal,
            now: started,
            timestamp: clock.timestamp(),
        };
        catch_unwind(AssertUnwindSafe(|| controller.reconcile(&mut context, key)))
    };

    let report = match result {
        Ok(Ok(report)) => report,
        Ok(Err(error)) => ReconcileReport::new(Outcome::Terminal {
            reason: error.reason,
        }),
        Err(_panic) => ReconcileReport::new(Outcome::Terminal {
            reason: Reason::new("Panic"),
        }),
    };
    let after: (Generation, Generation) = store.get(key).ok().flatten().map_or(before, |view| {
        (view.meta().generation, view.meta().observed_generation)
    });

    journal.record(JournalEntry {
        reconcile_id,
        controller: definition.name,
        key: *key,
        generation: before.0,
        observed_generation: after.1,
        outcome: report.outcome,
        duration: clock.now().saturating_duration_since(started),
        actions: &report.actions,
        effects: &report.effects,
    });

    report.outcome
}
