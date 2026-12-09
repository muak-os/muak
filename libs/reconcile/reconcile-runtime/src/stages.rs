//! Fixed-capacity buffers a machine fills during one step.

use core::marker::PhantomData;

use reconcile_core::condition::{Condition, Set};

/// Maximum number of actions one step can buffer.
pub const ACTION_CAPACITY: usize = 8;

/// Maximum number of effects one step can buffer.
pub const EFFECT_CAPACITY: usize = 8;

/// Store action a machine requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Adds a finalizer to the resource.
    AddFinalizer(&'static str),
    /// Removes a finalizer from the resource.
    RemoveFinalizer(&'static str),
}

/// Journal summary of an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionSummary {
    /// Kind of the action.
    pub action: &'static str,
    /// Finalizer the action names.
    pub value: &'static str,
}

impl From<Action> for ActionSummary {
    fn from(action: Action) -> Self {
        match action {
            Action::AddFinalizer(value) => Self {
                action: "add-finalizer",
                value,
            },
            Action::RemoveFinalizer(value) => Self {
                action: "remove-finalizer",
                value,
            },
        }
    }
}

/// Buffers the actions, status, conditions and effects of one step.
pub struct StepBuffer<Spec, Status, Effect> {
    actions: [Option<Action>; ACTION_CAPACITY],
    action_len: u8,
    status: Option<Status>,
    conditions: Set,
    effects: [Option<Effect>; EFFECT_CAPACITY],
    effect_len: u8,
    spec: PhantomData<Spec>,
}

impl<Spec, Status, Effect> StepBuffer<Spec, Status, Effect> {
    /// Builds an empty step buffer.
    #[must_use = "the buffer must be filled by the machine"]
    pub fn new() -> Self {
        Self {
            actions: [None; ACTION_CAPACITY],
            action_len: 0,
            status: None,
            conditions: Set::default(),
            effects: core::array::from_fn(|_| None),
            effect_len: 0,
            spec: PhantomData,
        }
    }

    /// Buffers an action, returning whether it fit.
    #[must_use = "the caller needs the insertion answer"]
    pub fn push_action(&mut self, action: Action) -> bool {
        let Some(slot) = self.actions.get_mut(usize::from(self.action_len)) else {
            return false;
        };
        *slot = Some(action);
        self.action_len = self.action_len.saturating_add(1);

        true
    }

    /// Buffers the status the machine computed.
    pub fn set_status(&mut self, status: Status) {
        self.status = Some(status);
    }

    /// Buffers a condition, returning whether it fit.
    #[must_use = "the caller needs the insertion answer"]
    pub fn set_condition(&mut self, condition: Condition) -> bool {
        let now = condition.last_transition_time;
        self.conditions.set(condition, now)
    }

    /// Buffers an effect, returning whether it fit.
    #[must_use = "the caller needs the insertion answer"]
    pub fn push_effect(&mut self, effect: Effect) -> bool {
        let Some(slot) = self.effects.get_mut(usize::from(self.effect_len)) else {
            return false;
        };
        *slot = Some(effect);
        self.effect_len = self.effect_len.saturating_add(1);

        true
    }

    /// Iterates over the buffered actions.
    pub fn actions(&self) -> impl Iterator<Item = &Action> + '_ {
        self.actions.iter().filter_map(Option::as_ref)
    }

    /// Returns the buffered status.
    #[must_use = "the status must be applied or inspected"]
    pub const fn status(&self) -> Option<&Status> {
        self.status.as_ref()
    }

    /// Takes the buffered status.
    pub const fn take_status(&mut self) -> Option<Status> {
        self.status.take()
    }

    /// Returns the buffered conditions.
    ///
    /// Merge with [`Set::set`]; the transition-time rule is applied there, not
    /// in the buffer.
    #[must_use = "the conditions must be applied or inspected"]
    pub const fn conditions(&self) -> &Set {
        &self.conditions
    }

    /// Iterates over the buffered effects.
    pub fn effects(&self) -> impl Iterator<Item = &Effect> + '_ {
        self.effects.iter().filter_map(Option::as_ref)
    }
}

impl<Spec, Status, Effect> Default for StepBuffer<Spec, Status, Effect> {
    fn default() -> Self {
        Self::new()
    }
}
