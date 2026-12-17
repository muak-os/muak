//! JSON request body parsing for the write routes.

use reconcile_core::definition::{Definition, ValidationErrors};
use reconcile_core::key::Name;
use reconcile_core::meta::Generation;
use reconcile_core::registry::Registry;
use reconcile_store::document::Document;
use reconcile_store::updates::StatusUpdate;
use serde_json::{Map, Value};

use crate::codec::{self, KindJson};
use crate::errors::{ApiError, field_error};

const APPLY_FIELDS: &[&str] = &["api_version", "kind", "name", "spec"];
const STATUS_FIELDS: &[&str] = &["observed_generation", "status"];

/// Parses an apply body into typed documents, decoding each spec through its kind codec.
pub(crate) fn parse_apply(
    body: &[u8],
    registry: Registry,
    codecs: &'static [&'static dyn KindJson],
) -> Result<Vec<Document>, ApiError> {
    let value = parse_json(body)?;
    let Value::Array(entries) = value else {
        return Err(bad("body must be an array of documents"));
    };

    let mut documents = Vec::with_capacity(entries.len());
    for (index, entry) in entries.into_iter().enumerate() {
        let context = format!("documents[{index}]");
        let Value::Object(mut fields) = entry else {
            return Err(bad(format!("{context} must be an object")));
        };
        check_keys(&fields, APPLY_FIELDS, &context)?;
        let api_version = take_string(&mut fields, "api_version", &context)?;
        let kind = take_string(&mut fields, "kind", &context)?;
        let name_value = take_string(&mut fields, "name", &context)?;
        let name =
            Name::new(&name_value).map_err(|error| bad(format!("{context}.name: {error}")))?;
        let spec_value = fields
            .remove("spec")
            .ok_or_else(|| bad(format!("{context}: missing field spec")))?;

        let definition = resolve_document(registry, &api_version, &kind)?;
        let codec = codec::find(codecs, definition.spec_type()).ok_or(ApiError::Internal)?;
        let spec = codec
            .decode_spec(&spec_value)
            .map_err(|errors| ApiError::Invalid {
                document: Some(format!("{} {name}", definition.kind())),
                errors,
            })?;
        documents.push(Document {
            api_version: definition.api_version(),
            kind: definition.kind(),
            name,
            spec,
        });
    }

    Ok(documents)
}

/// Parses a status body into a tagged status update decoded through the kind codec.
pub(crate) fn parse_status(
    body: &[u8],
    definition: &Definition,
    codec: &dyn KindJson,
    name: Name,
) -> Result<StatusUpdate, ApiError> {
    let value = parse_json(body)?;
    let Value::Object(mut fields) = value else {
        return Err(bad("status body must be an object"));
    };
    check_keys(&fields, STATUS_FIELDS, "status body")?;
    let observed = fields
        .remove("observed_generation")
        .ok_or_else(|| bad("status body: missing field observed_generation"))?;
    let observed = observed
        .as_u64()
        .ok_or_else(|| bad("status body: observed_generation must be an unsigned integer"))?;
    let status_value = fields
        .remove("status")
        .ok_or_else(|| bad("status body: missing field status"))?;
    let status = codec
        .decode_status(&status_value)
        .map_err(|errors| ApiError::Invalid {
            document: Some(format!("{} {name}", definition.kind())),
            errors,
        })?;

    Ok(StatusUpdate {
        observed_generation: Generation::new(observed),
        status,
    })
}

fn parse_json(body: &[u8]) -> Result<Value, ApiError> {
    serde_json::from_slice(body).map_err(|error| bad(format!("malformed JSON: {error}")))
}

fn resolve_document(
    registry: Registry,
    api_version: &str,
    kind: &str,
) -> Result<&'static Definition, ApiError> {
    let Some(definition) = registry
        .definitions()
        .iter()
        .find(|definition| definition.kind().as_str() == kind)
    else {
        return Err(ApiError::Invalid {
            document: None,
            errors: ValidationErrors::from(field_error("kind", "UnknownKind")),
        });
    };
    if definition.api_version().as_str() != api_version {
        return Err(ApiError::Invalid {
            document: None,
            errors: ValidationErrors::from(field_error("api_version", "UnknownApiVersion")),
        });
    }

    Ok(definition)
}

fn check_keys(object: &Map<String, Value>, known: &[&str], context: &str) -> Result<(), ApiError> {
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

fn bad(message: impl Into<String>) -> ApiError {
    ApiError::BadRequest {
        message: message.into(),
    }
}
