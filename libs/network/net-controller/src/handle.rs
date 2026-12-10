//! Controller handle wiring the link machine to the store and executor.

use core::time::Duration;
use std::time::Instant;

use net_resource::model::{Link, LinkSpec, LinkStatus};
use net_resource::strings;
use reconcile_core::key::Key;
use reconcile_core::meta::Generation;
use reconcile_core::resource::Resource as _;
use reconcile_core::spec::Conditioned as _;
use reconcile_core::text::Reason;
use reconcile_runtime::audit::{JournalEntry, JournalSink};
use reconcile_runtime::definitions::{Concurrency, ControllerDefinition, RateLimiterConfig};
use reconcile_runtime::effects::{AnyEffect as _, EffectResult, EffectSummary};
use reconcile_runtime::handles::{ControllerHandle, ReconcileContext};
use reconcile_runtime::machine::Machine as _;
use reconcile_runtime::outcome::{Outcome, ReconcileError, ReconcileReport, RetryClass};
use reconcile_runtime::stages::{Action, ActionSummary, StepBuffer};
use reconcile_store::errors::StoreError;
use reconcile_store::store::Precondition;
use reconcile_store::updates::StatusUpdate;

use crate::effects::{EffectId, LinkEffect};
use crate::logic::{LinkInput, LinkMachine};

/// Static definition of the link controller.
pub static CONTROLLER_DEFINITION: ControllerDefinition = ControllerDefinition {
    name: "link",
    group: "muak.dev",
    inputs: &[Link::KIND],
    outputs: &[Link::KIND],
    owns: &[Link::KIND],
    concurrency: Concurrency::Serial,
    rate_limiter: RateLimiterConfig {
        base: Duration::from_millis(5),
        cap: Duration::from_secs(1000),
        max_retries: 15,
    },
    sync_timeout: Duration::from_secs(5),
};

/// Controller that reconciles [`Link`] resources.
#[derive(Debug, Default)]
pub struct LinkController {
    machine: LinkMachine,
    last_effect: Option<(Key, EffectId, EffectResult)>,
}

impl LinkController {
    /// Builds a controller that has not executed an effect yet.
    #[must_use = "the controller must be registered or driven"]
    pub const fn new() -> Self {
        Self {
            machine: LinkMachine::new(),
            last_effect: None,
        }
    }
}

impl ControllerHandle for LinkController {
    fn definition(&self) -> &ControllerDefinition {
        &CONTROLLER_DEFINITION
    }

    fn next_wake(&self, now: Instant) -> Option<Instant> {
        self.machine.next_wake(now)
    }

    fn reconcile(
        &mut self,
        ctx: &mut ReconcileContext<'_>,
        key: &Key,
    ) -> Result<ReconcileReport, ReconcileError> {
        reconcile(self, ctx, key)
    }
}

struct ForwardJournal<'a> {
    sink: &'a mut dyn JournalSink,
}

impl JournalSink for ForwardJournal<'_> {
    fn record(&mut self, entry: JournalEntry<'_>) {
        self.sink.record(entry);
    }
}

fn reconcile(
    controller: &mut LinkController,
    ctx: &mut ReconcileContext<'_>,
    key: &Key,
) -> Result<ReconcileReport, ReconcileError> {
    let view = match ctx.store.get(key) {
        Ok(view) => view,
        Err(error) => return Ok(store_report(error)),
    };
    let Some(view) = view else {
        return Ok(ReconcileReport::from(Outcome::Done));
    };
    let spec = view.spec().downcast_ref::<LinkSpec>().cloned();
    let observed = view.status().downcast_ref::<LinkStatus>().cloned();
    let (Some(spec), Some(status)) = (spec, observed) else {
        return Err(ReconcileError::new(Reason::new(strings::TYPE_MISMATCH)));
    };
    let generation = view.meta().generation;
    let link = Link::new(view.meta().clone(), spec, status.clone());

    let effect = match controller.last_effect {
        Some((effect_key, id, result)) if effect_key == *key => {
            controller.last_effect = None;
            Some((id, result))
        }
        _ => None,
    };
    let input = LinkInput {
        key: *key,
        link: Some(link),
        effect,
        timestamp: ctx.timestamp,
    };
    let mut buffer = StepBuffer::new();
    let mut journal = ForwardJournal {
        sink: &mut *ctx.journal,
    };
    let outcome = controller
        .machine
        .step(ctx.now, input, &mut buffer, &mut journal)
        .map_err(|_error| ReconcileError::new(Reason::new(strings::MACHINE_ERROR)))?;

    if let Err(error) = apply_status(ctx, key, generation, status, &buffer) {
        return Ok(store_report(error));
    }
    let actions = match apply_actions(ctx, key, &buffer) {
        Ok(actions) => actions,
        Err(error) => return Ok(store_report(error)),
    };
    let effects = execute_effects(controller, ctx, key, &buffer);

    Ok(ReconcileReport {
        outcome,
        actions,
        effects,
    })
}

fn apply_status(
    ctx: &mut ReconcileContext<'_>,
    key: &Key,
    generation: Generation,
    mut status: LinkStatus,
    buffer: &StepBuffer<LinkSpec, LinkStatus, LinkEffect>,
) -> Result<(), StoreError> {
    if buffer.conditions().is_empty() {
        return Ok(());
    }
    for condition in buffer.conditions().iter() {
        let _inserted = status
            .conditions_mut()
            .set(*condition, condition.last_transition_time);
    }
    ctx.store
        .update_status(
            key,
            StatusUpdate::new(generation, status),
            Precondition::default(),
            ctx.timestamp,
        )
        .map(|_version| ())
}

fn apply_actions(
    ctx: &mut ReconcileContext<'_>,
    key: &Key,
    buffer: &StepBuffer<LinkSpec, LinkStatus, LinkEffect>,
) -> Result<Vec<ActionSummary>, StoreError> {
    let mut summaries = Vec::new();
    for action in buffer.actions() {
        match *action {
            Action::AddFinalizer(name) => {
                ctx.store
                    .add_finalizer(key, name, Precondition::default(), ctx.timestamp)
            }
            Action::RemoveFinalizer(name) => {
                ctx.store
                    .remove_finalizer(key, name, Precondition::default(), ctx.timestamp)
            }
        }?;
        summaries.push(ActionSummary::from(*action));
    }

    Ok(summaries)
}

fn execute_effects(
    controller: &mut LinkController,
    ctx: &mut ReconcileContext<'_>,
    key: &Key,
    buffer: &StepBuffer<LinkSpec, LinkStatus, LinkEffect>,
) -> Vec<EffectSummary> {
    let mut effects = Vec::new();
    for effect in buffer.effects() {
        effects.push(effect.summary());
        let result = ctx.executor.execute(effect);
        controller.last_effect = Some((*key, effect.id(), result));
    }

    effects
}

fn store_report(error: StoreError) -> ReconcileReport {
    match error {
        StoreError::Conflict => ReconcileReport::from(Outcome::Retry {
            class: RetryClass::Transient,
        }),
        StoreError::NotFound
        | StoreError::Invalid { .. }
        | StoreError::Duplicate
        | StoreError::TypeMismatch => ReconcileReport::from(Outcome::Terminal {
            reason: Reason::new(strings::STORE_ERROR),
        }),
    }
}

#[cfg(test)]
mod tests {
    use net_resource::strings;
    use reconcile_core::text::Reason;
    use reconcile_runtime::outcome::{Outcome, RetryClass};
    use reconcile_store::errors::StoreError;

    use super::store_report;

    #[test]
    fn conflict_is_transient() {
        // ARRANGE
        let error = StoreError::Conflict;

        // ACT
        let report = store_report(error);

        // ASSERT
        assert_eq!(
            report.outcome,
            Outcome::Retry {
                class: RetryClass::Transient
            }
        );
    }

    #[test]
    fn terminal_store_errors_are_reported_as_terminal() {
        // ARRANGE
        let error = StoreError::NotFound;

        // ACT
        let report = store_report(error);

        // ASSERT
        assert_eq!(
            report.outcome,
            Outcome::Terminal {
                reason: Reason::new(strings::STORE_ERROR)
            }
        );
    }
}
