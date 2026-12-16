//! Decoder contract for concrete resource specs.

use alloc::boxed::Box;
use core::any::{Any, TypeId};

/// Decodes a TOML table into a concrete spec value.
pub trait SpecDecoder: Sync {
    /// Decodes a spec table.
    ///
    /// # Errors
    ///
    /// Returns [`SpecError`] when a field is missing or invalid.
    fn decode(&self, table: &toml::Table) -> Result<Box<dyn Any + Send + Sync>, SpecError>;

    /// Returns the type identifier of the decoded spec.
    fn type_id(&self) -> TypeId;
}

/// Failure returned while decoding a spec table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecError {
    /// Field the failure points at.
    pub field: String,
    /// Human readable reason for the failure.
    pub reason: String,
}

impl SpecError {
    /// Builds a spec error from its parts.
    #[must_use = "the error must be returned to the caller"]
    pub fn new<F: Into<String>, R: Into<String>>(field: F, reason: R) -> Self {
        Self {
            field: field.into(),
            reason: reason.into(),
        }
    }
}
