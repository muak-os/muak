//! Typed resource trait.

use crate::key::Kind;
use crate::meta::Meta;
use crate::spec::{Spec, Status};

/// A concrete resource kind with typed spec and status.
pub trait Resource: Clone + 'static {
    /// Kind of the resource.
    const KIND: Kind;

    /// Typed spec of the resource.
    type Spec: Spec;
    /// Typed status of the resource.
    type Status: Status;

    /// Returns the resource metadata.
    fn meta(&self) -> &Meta;

    /// Returns the resource metadata mutably.
    fn meta_mut(&mut self) -> &mut Meta;

    /// Builds a resource from its parts.
    #[must_use = "the resource must be stored or used"]
    fn new(meta: Meta, spec: Self::Spec, status: Self::Status) -> Self;

    /// Returns the resource spec.
    fn spec(&self) -> &Self::Spec;

    /// Returns the resource spec mutably.
    fn spec_mut(&mut self) -> &mut Self::Spec;

    /// Returns the resource status.
    fn status(&self) -> &Self::Status;

    /// Returns the resource status mutably.
    fn status_mut(&mut self) -> &mut Self::Status;
}
