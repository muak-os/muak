//! Per-kind JSON codec seam and unknown-field rejection.

use core::any::{Any, TypeId};

use reconcile_core::definition::{ValidationError, ValidationErrors};
use reconcile_core::text::{FieldPath, Reason};
use serde_json::Value;

/// Encodes and decodes one kind's spec and status as JSON.
pub trait KindJson: Sync {
    /// Decodes a spec from a JSON value.
    ///
    /// # Errors
    ///
    /// Returns every field failure reported by the decoder.
    fn decode_spec(&self, value: &Value) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors>;

    /// Decodes a status from a JSON value.
    ///
    /// # Errors
    ///
    /// Returns every field failure reported by the decoder.
    fn decode_status(&self, value: &Value) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors>;

    /// Encodes a spec as JSON, returning `None` for a mismatched concrete type.
    fn encode_spec(&self, spec: &(dyn Any + Send + Sync)) -> Option<Value>;

    /// Encodes a status as JSON, returning `None` for a mismatched concrete type.
    fn encode_status(&self, status: &(dyn Any + Send + Sync)) -> Option<Value>;

    /// Returns the type identifier of the concrete spec.
    fn spec_type(&self) -> TypeId;

    /// Returns the type identifier of the concrete status.
    fn status_type(&self) -> TypeId;
}

/// Appends one `unknown field` failure for every JSON key outside `known`.
pub fn reject_unknown_json(
    object: &serde_json::Map<String, Value>,
    known: &[&str],
    errors: &mut ValidationErrors,
) {
    for key in object.keys() {
        if !known.contains(&key.as_str()) {
            errors.push(ValidationError::new(
                FieldPath::owned(key),
                Reason::new("unknown field"),
            ));
        }
    }
}

/// Finds the codec that decodes or encodes the given spec type.
pub(crate) fn find(
    codecs: &'static [&'static dyn KindJson],
    spec_type: TypeId,
) -> Option<&'static dyn KindJson> {
    codecs
        .iter()
        .copied()
        .find(|codec| codec.spec_type() == spec_type)
}
