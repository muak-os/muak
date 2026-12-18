//! Default value handling for generated serde attributes.

use serde_json::Value;

use crate::error::{CodegenError, Location};
use crate::{default_array, default_object, default_scalar, ident, literal};

/// Returns whether a default matches the generated type default.
pub(crate) fn is_trivial(schema: &Value, value: &Value) -> bool {
    let Some(object) = schema.as_object() else {
        return false;
    };
    let Some(schema_type) = object.get("type").and_then(Value::as_str) else {
        return false;
    };
    match schema_type {
        "boolean" => value.as_bool() == Some(false),
        "integer" => value.as_i64() == Some(0) || value.as_u64() == Some(0),
        "number" => value.as_f64() == Some(0.0),
        "string" => {
            if object.contains_key("enum") {
                true
            } else {
                value.as_str() == Some("")
            }
        }
        "array" => value.as_array().is_some_and(Vec::is_empty),
        _ => false,
    }
}

/// Renders a Rust expression constructing a schema default value.
pub(crate) fn expression(
    kind: &str,
    schema: &Value,
    value: &Value,
    hint: &str,
    location: &Location<'_>,
) -> Result<String, CodegenError> {
    let Some(object) = schema.as_object() else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "schema must be an object",
        ));
    };
    let Some(schema_type) = object.get("type").and_then(Value::as_str) else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "schema requires a string `type`",
        ));
    };
    if let Some(raw_enum) = object.get("enum") {
        return enum_expression(kind, schema_type, raw_enum, value, hint, location);
    }
    match schema_type {
        "boolean" => match value.as_bool() {
            Some(flag) => Ok(String::from(if flag { "true" } else { "false" })),
            None => Err(CodegenError::unsupported(
                kind,
                location,
                "default value must be a boolean",
            )),
        },
        "integer" => default_scalar::integer_expression(kind, value, location),
        "number" => default_scalar::number_expression(kind, value, location),
        "string" => match value.as_str() {
            Some(text) => Ok(format!("String::from({})", literal::string(text))),
            None => Err(CodegenError::unsupported(
                kind,
                location,
                "default value must be a string",
            )),
        },
        "array" => default_array::expression(kind, object, value, hint, location),
        "object" => default_object::expression(kind, object, value, hint, location),
        other => Err(CodegenError::unsupported(
            kind,
            location,
            format!("unsupported schema type `{other}`"),
        )),
    }
}

fn enum_expression(
    kind: &str,
    schema_type: &str,
    raw_enum: &Value,
    value: &Value,
    hint: &str,
    location: &Location<'_>,
) -> Result<String, CodegenError> {
    if schema_type != "string" {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "enum is supported only on string schemas",
        ));
    }
    let Some(text) = value.as_str() else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "default value must be a string for enum schema",
        ));
    };
    let Some(items) = raw_enum.as_array() else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "`enum` must be an array",
        ));
    };
    if !items.iter().any(|item| item.as_str() == Some(text)) {
        return Err(CodegenError::unsupported(
            kind,
            location,
            format!("default value `{text}` is not an enum value"),
        ));
    }

    Ok(format!("{hint}::{}", ident::variant_name(text)))
}
