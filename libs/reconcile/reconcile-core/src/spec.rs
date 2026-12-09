//! Marker traits for resource specs and statuses.

/// Desired state of a resource.
pub trait Spec: Clone + Default + PartialEq + 'static {}

impl<T: Clone + Default + PartialEq + 'static> Spec for T {}

/// Observed state of a resource.
pub trait Status: Clone + Default + 'static {}

impl<T: Clone + Default + 'static> Status for T {}
