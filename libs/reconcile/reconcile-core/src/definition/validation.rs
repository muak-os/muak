//! Constructors and rendering for validation context and error types.

use alloc::vec::Vec;

use super::{ValidationContext, ValidationError, ValidationErrors};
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

impl ValidationErrors {
    /// Builds an empty failure collection.
    #[must_use = "the collection must be populated or checked"]
    pub const fn new() -> Self {
        Self { errors: Vec::new() }
    }

    /// Appends a failure to the collection.
    pub fn push(&mut self, error: ValidationError) {
        self.errors.push(error);
    }

    /// Returns whether no failure has been recorded.
    #[must_use = "callers need to know whether validation failed"]
    pub const fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    /// Returns the number of recorded failures.
    #[must_use = "callers need the failure count"]
    pub const fn len(&self) -> usize {
        self.errors.len()
    }

    /// Iterates over the recorded failures in report order.
    #[must_use = "callers need to inspect every failure"]
    pub fn iter(&self) -> impl Iterator<Item = &ValidationError> + '_ {
        self.errors.iter()
    }

    /// Returns `Ok(())` when empty and `Err(self)` otherwise.
    ///
    /// # Errors
    ///
    /// Returns the collection when it holds at least one failure.
    pub fn finish(self) -> Result<(), Self> {
        if self.is_empty() { Ok(()) } else { Err(self) }
    }
}

impl core::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

impl core::fmt::Display for ValidationErrors {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut separator = "";
        for error in &self.errors {
            f.write_str(separator)?;
            write!(f, "{error}")?;
            separator = ", ";
        }

        Ok(())
    }
}

impl core::error::Error for ValidationErrors {}

impl From<ValidationError> for ValidationErrors {
    fn from(error: ValidationError) -> Self {
        let mut errors = Self::new();
        errors.push(error);

        errors
    }
}

impl FromIterator<ValidationError> for ValidationErrors {
    fn from_iter<T: IntoIterator<Item = ValidationError>>(iter: T) -> Self {
        Self {
            errors: iter.into_iter().collect(),
        }
    }
}
