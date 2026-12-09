//! Observation batches produced by observers.

use core::any::Any;
use std::time::Instant;

/// Source of observed state the runtime feeds back into machines.
pub trait Observer: Send {
    /// Returns the next instant the observer wants to run, if any.
    fn next_wake(&self, now: Instant) -> Option<Instant>;

    /// Collects one batch of observations.
    fn observe(&mut self, now: Instant) -> ObservationBatch;
}

/// Type-erased batch of observations.
#[derive(Default)]
pub struct ObservationBatch {
    items: Vec<Box<dyn Any + Send>>,
}

impl ObservationBatch {
    /// Builds an empty batch.
    #[must_use = "the batch must be stored or used"]
    pub const fn new() -> Self {
        Self { items: Vec::new() }
    }

    /// Adds one observation of type `T`.
    pub fn push<T: Any + Send>(&mut self, item: T) {
        self.items.push(Box::new(item));
    }

    /// Iterates over the observations of type `T`.
    pub fn iter<T: Any>(&self) -> impl Iterator<Item = &T> + '_ {
        self.items
            .iter()
            .filter_map(|item| item.downcast_ref::<T>())
    }

    /// Returns the number of stored observations.
    #[must_use = "the caller needs the count"]
    pub const fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns whether no observation is stored.
    #[must_use = "the caller needs the emptiness answer"]
    pub const fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}
