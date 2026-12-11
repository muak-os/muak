//! Conditions attached to a resource status.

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

/// Type of a condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Type(&'static str);

impl Type {
    /// Summary condition reporting whether the resource is ready.
    pub const READY: Self = Self::new("Ready");
    /// Condition reporting an in-flight change.
    pub const PROGRESSING: Self = Self::new("Progressing");
    /// Condition reporting a failure.
    pub const DEGRADED: Self = Self::new("Degraded");

    /// Wraps a static condition type string.
    #[must_use = "the condition type must be stored or used"]
    pub const fn new(value: &'static str) -> Self {
        Self(value)
    }

    /// Returns the condition type string.
    #[must_use = "callers need the string value"]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl core::fmt::Display for Type {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.0)
    }
}

/// One observed condition of a resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// Bounded set of conditions keyed by [`Type`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Set {
    entries: [Option<Condition>; Set::CAPACITY],
}

impl Set {
    /// Maximum number of conditions a resource can hold.
    pub const CAPACITY: usize = 8;

    /// Inserts or replaces a condition, returning whether the set changed.
    ///
    /// `last_transition_time` is set to `now` only when the condition is new or
    /// its status changed. Re-setting a condition with the same status keeps the
    /// original transition time.
    ///
    /// Returns `true` when the condition was stored or replaced and `false` when
    /// the set is full and nothing changed.
    #[must_use = "the caller needs the insertion answer"]
    pub fn set(&mut self, next: Condition, now: Timestamp) -> bool {
        if let Some(existing) = self.get_mut(next.type_) {
            let transition = transition_time(existing, next.status, now);
            *existing = Condition {
                last_transition_time: transition,
                ..next
            };
            return true;
        }

        let Some(slot) = self.entries.iter_mut().find(|slot| slot.is_none()) else {
            return false;
        };
        *slot = Some(Condition {
            last_transition_time: now,
            ..next
        });

        true
    }

    /// Returns the condition of the given type.
    #[must_use = "the caller needs the condition"]
    pub fn get(&self, type_: Type) -> Option<&Condition> {
        self.iter().find(|condition| condition.type_ == type_)
    }

    /// Iterates over the stored conditions.
    pub fn iter(&self) -> impl Iterator<Item = &Condition> + '_ {
        self.entries.iter().filter_map(Option::as_ref)
    }

    /// Returns whether the set is empty.
    #[must_use = "the caller needs the emptiness answer"]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the number of stored conditions.
    #[must_use = "the caller needs the count"]
    pub fn len(&self) -> usize {
        self.iter().count()
    }

    /// Returns whether the set is at capacity.
    #[must_use = "the caller needs the fullness answer"]
    pub fn is_full(&self) -> bool {
        self.entries.iter().all(Option::is_some)
    }

    /// Removes the condition of the given type.
    pub fn remove(&mut self, type_: Type) -> bool {
        let Some(slot) = self.entries.iter_mut().find(|slot| {
            slot.as_ref()
                .is_some_and(|condition| condition.type_ == type_)
        }) else {
            return false;
        };
        *slot = None;

        true
    }

    fn get_mut(&mut self, type_: Type) -> Option<&mut Condition> {
        self.entries
            .iter_mut()
            .filter_map(Option::as_mut)
            .find(|condition| condition.type_ == type_)
    }
}

impl PartialEq for Set {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|condition| other.get(condition.type_) == Some(condition))
    }
}

impl Eq for Set {}

fn transition_time(existing: &Condition, status: State, now: Timestamp) -> Timestamp {
    if existing.status == status {
        existing.last_transition_time
    } else {
        now
    }
}
