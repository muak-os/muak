//! Constructors and rendering for validation context and error types.

use super::{ValidationContext, ValidationError};
use crate::key::{Name, Namespace};
use crate::text::{FieldPath, Reason};

impl ValidationContext {
    /// Builds a validation context from its parts.
    #[must_use = "the context must be passed to validation"]
    pub const fn new(namespace: Namespace, name: Name) -> Self {
        Self { namespace, name }
    }
}

impl ValidationError {
    /// Builds a validation error from its parts.
    #[must_use = "the error must be returned to the caller"]
    pub const fn new(field: FieldPath, reason: Reason) -> Self {
        Self { field, reason }
    }
}

impl core::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}
