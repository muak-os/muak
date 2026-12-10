//! Step buffer helpers for the link state machine.

use net_resource::model::{Link, LinkSpec, LinkStatus};
use net_resource::strings;
use reconcile_core::condition::{Condition, State, Type};
use reconcile_core::key::Key;
use reconcile_core::meta::{Generation, Timestamp};
use reconcile_core::resource::Resource as _;
use reconcile_core::text::{Message, Reason};
use reconcile_runtime::effects::EffectResult;
use reconcile_runtime::outcome::Outcome;
use reconcile_runtime::stages::{Action, StepBuffer};

use crate::effects::{EffectId, LinkEffect};
use crate::logic::{FINALIZER, RETRY_DELAY};

pub(crate) struct Step<'a> {
    out: &'a mut StepBuffer<LinkSpec, LinkStatus, LinkEffect>,
    key: Key,
    generation: Generation,
    timestamp: Timestamp,
}

impl<'a> Step<'a> {
    pub(crate) const fn new(
        out: &'a mut StepBuffer<LinkSpec, LinkStatus, LinkEffect>,
        key: Key,
        generation: Generation,
        timestamp: Timestamp,
    ) -> Self {
        Self {
            out,
            key,
            generation,
            timestamp,
        }
    }

    pub(crate) fn condition(
        &mut self,
        type_: Type,
        state: State,
        reason: Reason,
        message: &'static str,
    ) {
        let _inserted = self.out.set_condition(Condition {
            type_,
            status: state,
            reason,
            message: Message::new(message),
            observed_generation: self.generation,
            last_transition_time: self.timestamp,
        });
    }

    pub(crate) fn action(&mut self, action: Action) {
        let _pushed = self.out.push_action(action);
    }

    pub(crate) fn effect(&mut self, effect: LinkEffect) {
        let _pushed = self.out.push_effect(effect);
    }

    pub(crate) const fn key(&self) -> Key {
        self.key
    }
}

pub(crate) fn deleting(
    last_effect: &mut Option<(Key, EffectId)>,
    step: &mut Step<'_>,
    link: &Link,
    effect: Option<(EffectId, EffectResult)>,
) -> Outcome {
    if let Some((EffectId::Delete, EffectResult::Succeeded)) = effect {
        step.action(Action::RemoveFinalizer(FINALIZER));
        return Outcome::Done;
    }
    if let Some((EffectId::Delete, EffectResult::Failed { reason, class })) = effect {
        step.condition(
            Type::DEGRADED,
            State::True,
            reason,
            strings::EFFECT_FAILED_MESSAGE,
        );
        return Outcome::Retry { class };
    }
    step.effect(LinkEffect::Delete {
        name: link.meta().key.name,
    });
    *last_effect = Some((step.key(), EffectId::Delete));
    step.condition(
        Type::PROGRESSING,
        State::True,
        Reason::new(strings::DELETING),
        strings::DELETING_MESSAGE,
    );

    Outcome::Requeue { after: RETRY_DELAY }
}

pub(crate) fn admin(
    last_effect: &mut Option<(Key, EffectId)>,
    step: &mut Step<'_>,
    link: &Link,
) -> Outcome {
    let up = link.spec().up;
    let name = link.meta().key.name;
    let effect = if up {
        LinkEffect::SetUp { name }
    } else {
        LinkEffect::SetDown { name }
    };
    let (id, reason, message) = if up {
        (
            EffectId::SetUp,
            strings::SETTING_UP,
            strings::SETTING_UP_MESSAGE,
        )
    } else {
        (
            EffectId::SetDown,
            strings::SETTING_DOWN,
            strings::SETTING_DOWN_MESSAGE,
        )
    };
    step.effect(effect);
    *last_effect = Some((step.key(), id));
    step.condition(Type::PROGRESSING, State::True, Reason::new(reason), message);

    Outcome::Requeue { after: RETRY_DELAY }
}

pub(crate) fn converge(step: &mut Step<'_>) {
    let reason = Reason::new(strings::CONVERGED);
    step.condition(Type::READY, State::True, reason, strings::CONVERGED_MESSAGE);
    step.condition(
        Type::PROGRESSING,
        State::False,
        reason,
        strings::CONVERGED_MESSAGE,
    );
    step.condition(
        Type::DEGRADED,
        State::False,
        reason,
        strings::CONVERGED_MESSAGE,
    );
}
