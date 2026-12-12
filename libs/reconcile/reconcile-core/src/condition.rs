//! Conditions attached to a resource status.

use core::fmt;

use crate::bounded::{self, InsertError};
use crate::meta::{Generation, Timestamp};
use crate::text::{Message, Reason};

/// Truth value of a condition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// The condition holds.
    True,
    /// The condition does not hold.
    False,
    /// The condition state is not known.
    #[default]
    Unknown,
}

str_newtype!(
    /// Type of a condition.
    Type
);

impl Type {
    /// Summary condition reporting whether the resource is ready.
    pub const READY: Self = Self::new("Ready");
    /// Condition reporting an in-flight change.
    pub const PROGRESSING: Self = Self::new("Progressing");
    /// Condition reporting a failure.
    pub const DEGRADED: Self = Self::new("Degraded");
}

/// One observed condition of a resource.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    /// Type of the condition.
    pub type_: Type,
    /// Truth value of the condition.
    pub status: State,
    /// Short reason code.
    pub reason: Reason,
    /// Human readable message.
    pub message: Message,
    /// Generation the condition describes.
    pub observed_generation: Generation,
    /// Time the status last changed.
    pub last_transition_time: Timestamp,
}

impl bounded::Entry for Condition {
    type Key = Type;

    fn key(&self) -> Type {
        self.type_
    }
}

/// Bounded set of conditions keyed by [`Type`].
pub type Set = bounded::Set<Condition, 8>;

impl Set {
    /// Inserts or replaces a condition, moving `last_transition_time` to `now` only when new or the status changed.
    ///
    /// # Errors
    ///
    /// Returns [`InsertError::Full`] when adding a new condition type to a full set; replacing an existing type always succeeds.
    #[must_use = "the caller needs the insertion result"]
    pub fn set(&mut self, next: Condition, now: Timestamp) -> Result<(), InsertError> {
        self.upsert(
            Condition {
                last_transition_time: now,
                ..next
            },
            |existing, incoming| Condition {
                last_transition_time: transition_time(existing, incoming.status, now),
                ..incoming
            },
        )
    }
}

/// Returns the timestamp to store when the status of the existing condition did or did not change.
fn transition_time(existing: &Condition, status: State, now: Timestamp) -> Timestamp {
    if existing.status == status {
        existing.last_transition_time
    } else {
        now
    }
}
