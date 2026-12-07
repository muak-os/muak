//! Marker traits for resource specs and statuses.

/// Desired state of a resource.
pub trait Spec: Clone + Default + 'static {}

impl<T: Clone + Default + 'static> Spec for T {}

/// Observed state of a resource.
pub trait Status: Clone + Default + 'static {}

impl<T: Clone + Default + 'static> Status for T {}
