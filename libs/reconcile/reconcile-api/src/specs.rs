//! JSON encoder and decoder contracts for concrete resource specs.

use core::any::{Any, TypeId};
use core::fmt;

use reconcile_core::text::{FieldPath, Reason};
use serde_json::Value;

use crate::errors::ApiError;

/// Decodes and encodes the spec of a resource kind as JSON.
pub trait SpecJson: Sync {
    /// Decodes a spec from a JSON value.
    ///
    /// # Errors
    ///
    /// Returns [`JsonError`] when a field is missing or invalid.
    fn decode(&self, value: &Value) -> Result<Box<dyn Any>, JsonError>;

    /// Encodes a typed spec as a JSON value.
    ///
    /// # Errors
    ///
    /// Returns [`JsonError`] when `spec` is not the concrete spec type.
    fn encode(&self, spec: &dyn Any) -> Result<Value, JsonError>;

    /// Returns the type identifier of the decoded spec.
    fn type_id(&self) -> TypeId;
}

/// Decodes and encodes the status of a resource kind as JSON.
pub trait StatusJson: Sync {
    /// Decodes a status from a JSON value.
    ///
    /// # Errors
    ///
    /// Returns [`JsonError`] when a field is missing or invalid.
    fn decode(&self, value: &Value) -> Result<Box<dyn Any>, JsonError>;

    /// Encodes a typed status as a JSON value.
    ///
    /// # Errors
    ///
    /// Returns [`JsonError`] when `status` is not the concrete status type.
    fn encode(&self, status: &dyn Any) -> Result<Value, JsonError>;

    /// Returns the type identifier of the decoded status.
    fn type_id(&self) -> TypeId;
}

/// Failure returned while decoding or encoding a JSON spec or status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JsonError {
    /// Field the failure points at.
    pub field: FieldPath,
    /// Short reason code for the failure.
    pub reason: Reason,
}

impl JsonError {
    /// Builds a JSON error from its parts.
    #[must_use = "the error must be returned to the caller"]
    pub const fn new(field: FieldPath, reason: Reason) -> Self {
        Self { field, reason }
    }
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

impl core::error::Error for JsonError {}

impl From<JsonError> for ApiError {
    fn from(error: JsonError) -> Self {
        Self::Invalid {
            field: error.field,
            reason: error.reason,
        }
    }
}
