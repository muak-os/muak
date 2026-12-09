//! Marker traits for resource specs and statuses.

use crate::condition::Set;

/// Desired state of a resource.
pub trait Spec: Clone + Default + PartialEq + 'static {}

impl<T: Clone + Default + PartialEq + 'static> Spec for T {}

/// Observed state of a resource.
pub trait Status: Clone + Default + 'static {}

impl<T: Clone + Default + 'static> Status for T {}

/// Status that exposes a condition set.
pub trait Conditioned: Status {
    /// Returns the condition set.
    fn conditions(&self) -> &Set;

    /// Returns the condition set mutably.
    fn conditions_mut(&mut self) -> &mut Set;
}
