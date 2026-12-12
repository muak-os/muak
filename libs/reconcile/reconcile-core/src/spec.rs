//! Marker traits for resource specs and statuses.

use crate::condition::Set;

/// Desired state of a resource.
pub trait Spec: Clone + Default + PartialEq + Send + Sync + 'static {}

impl<T: Clone + Default + PartialEq + Send + Sync + 'static> Spec for T {}

/// Observed state of a resource.
pub trait Status: Clone + Default + Send + Sync + 'static {}

impl<T: Clone + Default + Send + Sync + 'static> Status for T {}

/// Status that exposes a condition set.
pub trait Conditioned: Status {
    /// Returns the condition set.
    fn conditions(&self) -> &Set;

    /// Returns the condition set mutably.
    fn conditions_mut(&mut self) -> &mut Set;
}
