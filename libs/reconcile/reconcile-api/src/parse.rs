//! Strict JSON request body parsing for apply, status, and finalizer writes.

use reconcile_core::meta::Generation;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::errors::ApiError;

/// Parsed status update body.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StatusBody {
    /// Observed generation supplied by the writer.
    #[serde(deserialize_with = "deserialize_generation")]
    pub(crate) observed_generation: Generation,
    /// Replacement status document.
    pub(crate) status: Value,
}

/// Parsed finalizer update body.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FinalizerBody {
    /// Complete replacement finalizer list.
    #[serde(deserialize_with = "deserialize_finalizers")]
    pub(crate) finalizers: Vec<String>,
}

/// Parsed JSON apply document before definition resolution and name validation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ApplyDocument {
    /// Requested API version.
    #[serde(deserialize_with = "deserialize_api_version")]
    pub(crate) api_version: String,
    /// Requested kind.
    #[serde(deserialize_with = "deserialize_kind")]
    pub(crate) kind: String,
    /// Raw resource name before base validation.
    #[serde(deserialize_with = "deserialize_name")]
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
        if !entry.is_object() {
            return Err(bad(format!("{context} must be an object")));
        }
        let document =
            serde_json::from_value(entry).map_err(|error| document_error(&error, &context))?;
        documents.push(document);
    }

    Ok(documents)
}

/// Parses a status update body with exact keys and an unsigned observed generation.
pub(crate) fn status(body: &[u8]) -> Result<StatusBody, ApiError> {
    let value = parse_json(body)?;
    if !value.is_object() {
        return Err(bad(String::from("status body must be an object")));
    }
    serde_json::from_value(value).map_err(|error| status_error(&error))
}

/// Parses a finalizer update body with an exact `finalizers` string array.
pub(crate) fn finalizers(body: &[u8]) -> Result<FinalizerBody, ApiError> {
    let value = parse_json(body)?;
    if !value.is_object() {
        return Err(bad(String::from("finalizers body must be an object")));
    }
    serde_json::from_value(value).map_err(|error| finalizers_error(&error))
}

fn parse_json(body: &[u8]) -> Result<Value, ApiError> {
    serde_json::from_slice(body).map_err(|error| bad(format!("malformed JSON: {error}")))
}

fn document_error(error: &serde_json::Error, context: &str) -> ApiError {
    let message = error.to_string();
    if let Some(field) = unknown_field(&message) {
        return bad(format!("{context}: unknown field {field}"));
    }
    if let Some(field) = missing_field(&message) {
        return bad(format!("{context}: missing field {field}"));
    }

    bad(format!("{context}.{message}"))
}

fn status_error(error: &serde_json::Error) -> ApiError {
    let message = error.to_string();
    if let Some(field) = unknown_field(&message) {
        return bad(format!("status body: unknown field {field}"));
    }
    if let Some(field) = missing_field(&message) {
        return bad(format!("status body: missing field {field}"));
    }

    bad(format!("status body: {message}"))
}

fn finalizers_error(error: &serde_json::Error) -> ApiError {
    let message = error.to_string();
    if let Some(field) = unknown_field(&message) {
        return bad(format!("finalizers body: unknown field {field}"));
    }
    if let Some(field) = missing_field(&message) {
        return bad(format!("finalizers body: missing field {field}"));
    }

    bad(format!("finalizers body: {message}"))
}

fn unknown_field(message: &str) -> Option<&str> {
    quoted_after(message, "unknown field `")
}

fn missing_field(message: &str) -> Option<&str> {
    quoted_after(message, "missing field `")
}

fn quoted_after<'a>(message: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = message.strip_prefix(prefix)?;

    rest.split('`').next()
}

fn deserialize_api_version<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    string_field(deserializer, "api_version")
}

fn deserialize_kind<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    string_field(deserializer, "kind")
}

fn deserialize_name<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    string_field(deserializer, "name")
}

fn string_field<'de, D>(deserializer: D, field: &str) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    let Value::String(text) = value else {
        return Err(D::Error::custom(format!("{field} must be a string")));
    };

    Ok(text)
}

fn deserialize_generation<'de, D>(deserializer: D) -> Result<Generation, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    let Some(raw) = value.as_u64() else {
        return Err(D::Error::custom(
            "observed_generation must be an unsigned integer",
        ));
    };

    Ok(Generation::new(raw))
}

fn deserialize_finalizers<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    let Value::Array(items) = value else {
        return Err(D::Error::custom("finalizers must be an array"));
    };
    let mut finalizers = Vec::with_capacity(items.len());
    for (index, item) in items.into_iter().enumerate() {
        let Value::String(text) = item else {
            return Err(D::Error::custom(format!(
                "finalizers[{index}] must be a string"
            )));
        };
        finalizers.push(text);
    }

    Ok(finalizers)
}

const fn bad(message: String) -> ApiError {
    ApiError::BadRequest { message }
}
