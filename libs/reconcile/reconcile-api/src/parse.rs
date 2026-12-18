//! Strict JSON request body parsing for apply, status, and finalizer writes.

use reconcile_core::meta::Generation;
use serde_json::{Map, Value};

use crate::errors::ApiError;

/// Parsed status update body.
pub(crate) struct StatusBody {
    /// Observed generation supplied by the writer.
    pub(crate) observed_generation: Generation,
    /// Replacement status document.
    pub(crate) status: Value,
}

/// Parsed finalizer update body.
pub(crate) struct FinalizerBody {
    /// Complete replacement finalizer list.
    pub(crate) finalizers: Vec<String>,
}

/// Parsed JSON apply document before definition resolution and name validation.
pub(crate) struct ApplyDocument {
    /// Requested API version.
    pub(crate) api_version: String,
    /// Requested kind.
    pub(crate) kind: String,
    /// Raw resource name before base validation.
    pub(crate) name: String,
    /// Raw spec value before schema validation.
    pub(crate) spec: Value,
}

/// Parses a JSON apply array into raw documents before resolution and validation.
pub(crate) fn apply_json(body: &[u8]) -> Result<Vec<ApplyDocument>, ApiError> {
    let value = parse_json(body)?;
    let Value::Array(entries) = value else {
        return Err(bad(String::from("body must be an array of documents")));
    };
    let mut documents = Vec::with_capacity(entries.len());
    for (index, entry) in entries.into_iter().enumerate() {
        let context = format!("documents[{index}]");
        let Value::Object(mut fields) = entry else {
            return Err(bad(format!("{context} must be an object")));
        };
        reject_unknown(&fields, &["api_version", "kind", "name", "spec"], &context)?;
        let api_version = take_string(&mut fields, "api_version", &context)?;
        let kind = take_string(&mut fields, "kind", &context)?;
        let name = take_string(&mut fields, "name", &context)?;
        let spec = fields
            .remove("spec")
            .ok_or_else(|| bad(format!("{context}: missing field spec")))?;
        documents.push(ApplyDocument {
            api_version,
            kind,
            name,
            spec,
        });
    }

    Ok(documents)
}

/// Parses a status update body with exact keys and an unsigned observed generation.
pub(crate) fn status(body: &[u8]) -> Result<StatusBody, ApiError> {
    let value = parse_json(body)?;
    let Value::Object(mut fields) = value else {
        return Err(bad(String::from("status body must be an object")));
    };
    reject_unknown(&fields, &["observed_generation", "status"], "status body")?;
    let observed = fields.remove("observed_generation").ok_or_else(|| {
        bad(String::from(
            "status body: missing field observed_generation",
        ))
    })?;
    let observed = observed.as_u64().ok_or_else(|| {
        bad(String::from(
            "status body: observed_generation must be an unsigned integer",
        ))
    })?;
    let status = fields
        .remove("status")
        .ok_or_else(|| bad(String::from("status body: missing field status")))?;

    Ok(StatusBody {
        observed_generation: Generation::new(observed),
        status,
    })
}

/// Parses a finalizer update body with an exact `finalizers` string array.
pub(crate) fn finalizers(body: &[u8]) -> Result<FinalizerBody, ApiError> {
    let value = parse_json(body)?;
    let Value::Object(mut fields) = value else {
        return Err(bad(String::from("finalizers body must be an object")));
    };
    reject_unknown(&fields, &["finalizers"], "finalizers body")?;
    let raw = fields
        .remove("finalizers")
        .ok_or_else(|| bad(String::from("finalizers body: missing field finalizers")))?;
    let Value::Array(items) = raw else {
        return Err(bad(String::from(
            "finalizers body: finalizers must be an array",
        )));
    };
    let mut finalizers = Vec::with_capacity(items.len());
    for (index, item) in items.into_iter().enumerate() {
        let Value::String(text) = item else {
            return Err(bad(format!(
                "finalizers body: finalizers[{index}] must be a string"
            )));
        };
        finalizers.push(text);
    }

    Ok(FinalizerBody { finalizers })
}

fn parse_json(body: &[u8]) -> Result<Value, ApiError> {
    serde_json::from_slice(body).map_err(|error| bad(format!("malformed JSON: {error}")))
}

fn reject_unknown(
    object: &Map<String, Value>,
    known: &[&str],
    context: &str,
) -> Result<(), ApiError> {
    for key in object.keys() {
        if !known.contains(&key.as_str()) {
            return Err(bad(format!("{context}: unknown field {key}")));
        }
    }

    Ok(())
}

fn take_string(
    fields: &mut Map<String, Value>,
    field: &str,
    context: &str,
) -> Result<String, ApiError> {
    let value = fields
        .remove(field)
        .ok_or_else(|| bad(format!("{context}: missing field {field}")))?;
    let Value::String(value) = value else {
        return Err(bad(format!("{context}.{field} must be a string")));
    };

    Ok(value)
}

const fn bad(message: String) -> ApiError {
    ApiError::BadRequest { message }
}
