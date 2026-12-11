//! Pure link state machine driving dummy links towards their spec.

use core::convert::Infallible;
use core::time::Duration;
use std::time::Instant;

use net_resource::model::{Link, LinkSpec, LinkStatus};
use net_resource::strings;
use reconcile_core::condition::{State, Type};
use reconcile_core::key::Key;
use reconcile_core::meta::Timestamp;
use reconcile_core::resource::Resource as _;
use reconcile_core::text::Reason;
use reconcile_runtime::audit::JournalSink;
use reconcile_runtime::effects::EffectResult;
use reconcile_runtime::machine::Machine;
use reconcile_runtime::outcome::Outcome;
use reconcile_runtime::stages::{Action, StepBuffer};

use crate::effects::{EffectId, LinkEffect};
use crate::step::{self, Step};

/// Finalizer the controller holds while the dummy link exists.
pub const FINALIZER: &str = "muak.dev/link";

/// Delay before the machine re-runs after emitting an effect.
pub const RETRY_DELAY: Duration = Duration::from_secs(1);

/// Input of one link machine step.
#[derive(Clone, Debug)]
pub struct LinkInput {
    /// Key of the link this step reconciles.
    pub key: Key,
    /// Desired and observed link, or [`None`] when the link is gone.
    pub link: Option<Link>,
    /// Last emitted effect and the result the executor returned for it.
    pub effect: Option<(EffectId, EffectResult)>,
    /// Time the store writes use.
    pub timestamp: Timestamp,
}

/// Link state machine.
#[derive(Debug, Default)]
pub struct LinkMachine {
    last_effect: Option<(Key, EffectId)>,
}

impl LinkMachine {
    /// Builds a machine that has not emitted an effect yet.
    #[must_use = "the machine must be driven"]
    pub const fn new() -> Self {
        Self { last_effect: None }
    }
}

impl Machine for LinkMachine {
    type Effect = LinkEffect;
    type Error = Infallible;
    type Input<'a> = LinkInput;
    type Spec = LinkSpec;
    type Status = LinkStatus;

    fn next_wake(&self, _now: Instant) -> Option<Instant> {
        None
    }

    fn step(
        &mut self,
        _now: Instant,
        input: Self::Input<'_>,
        out: &mut StepBuffer<Self::Spec, Self::Status, Self::Effect>,
        _journal: &mut impl JournalSink,
    ) -> Result<Outcome, Self::Error> {
        Ok(advance(self, input, out))
    }
}

fn advance(
    machine: &mut LinkMachine,
    input: LinkInput,
    out: &mut StepBuffer<LinkSpec, LinkStatus, LinkEffect>,
) -> Outcome {
    let expected = machine.last_effect.take();
    let effect = match input.effect {
        Some((id, result)) if expected == Some((input.key, id)) => Some((id, result)),
        _ => None,
    };
    let Some(link) = input.link else {
        return Outcome::Done;
    };
    let mut step = Step::new(out, input.key, link.meta().generation, input.timestamp);
    let name = link.meta().key.name;

    if link.meta().deletion_timestamp.is_some() {
        return step::deleting(&mut machine.last_effect, &mut step, &link, effect);
    }

    if let Some((_id, EffectResult::Failed { reason, class })) = effect {
        step.condition(
            Type::DEGRADED,
            State::True,
            reason,
            strings::EFFECT_FAILED_MESSAGE,
        );
        return Outcome::Retry { class };
    }

    if !link.meta().finalizers.contains(FINALIZER) {
        step.action(Action::AddFinalizer(FINALIZER));
    }

    if !link.status().ready {
        step.effect(LinkEffect::EnsureDummy { name });
        machine.last_effect = Some((input.key, EffectId::EnsureDummy));
        step.condition(
            Type::PROGRESSING,
            State::True,
            Reason::new(strings::CREATING_LINK),
            strings::CREATING_LINK_MESSAGE,
        );
        return Outcome::Requeue { after: RETRY_DELAY };
    }

    if let Some(mtu) = link.spec().mtu
        && link.status().mtu != Some(mtu)
    {
        step.effect(LinkEffect::SetMtu { name, mtu });
        machine.last_effect = Some((input.key, EffectId::SetMtu));
        step.condition(
            Type::PROGRESSING,
            State::True,
            Reason::new(strings::SETTING_MTU),
            strings::SETTING_MTU_MESSAGE,
        );
        return Outcome::Requeue { after: RETRY_DELAY };
    }

    if link.spec().up != link.status().admin {
        return step::admin(&mut machine.last_effect, &mut step, &link);
    }

    step::converge(&mut step);
    Outcome::Done
}
