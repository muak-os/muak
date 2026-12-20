//! Schema keyword parsing and generic constraints.

use serde_json::{Map, Value};

use super::node::{Node, SchemaType};
use crate::failure::SchemaError;

pub(super) fn parse_type(
    object: &Map<String, Value>,
    prefix: &str,
    allow_missing: bool,
) -> Result<Option<SchemaType>, SchemaError> {
    let path = join_path(prefix, "type");
    let Some(raw) = object.get("type") else {
        if allow_missing {
            return Ok(None);
        }
        return Err(SchemaError::new(path, "missing required keyword `type`"));
    };
    let Some(name) = raw.as_str() else {
        return Err(SchemaError::new(path, "`type` must be a string"));
    };
    let kind = match name {
        "boolean" => SchemaType::Boolean,
        "integer" => SchemaType::Integer,
        "number" => SchemaType::Number,
        "string" => SchemaType::String,
        "array" => SchemaType::Array,
        "object" => SchemaType::Object,
        other => {
            return Err(SchemaError::new(
                path,
                format!("unsupported type `{other}`"),
            ));
        }
    };

    Ok(Some(kind))
}

pub(super) fn check_keywords(
    object: &Map<String, Value>,
    prefix: &str,
    kind: Option<SchemaType>,
    allow_default: bool,
) -> Result<(), SchemaError> {
    for key in object.keys() {
        let allowed =
            is_generic(key) || is_type_specific(key, kind) || (key == "default" && allow_default);
        if !allowed {
            return Err(SchemaError::new(
                join_path(prefix, key),
                unsupported_message(key),
            ));
        }
    }

    Ok(())
}

pub(super) fn parse_generic(
    object: &Map<String, Value>,
    prefix: &str,
    node: &mut Node,
) -> Result<(), SchemaError> {
    if let Some(raw) = object.get("enum") {
        let path = join_path(prefix, "enum");
        let Some(items) = raw.as_array() else {
            return Err(SchemaError::new(path, "`enum` must be an array"));
        };
        if items.is_empty() {
            return Err(SchemaError::new(path, "`enum` must not be empty"));
        }
        node.enum_values = Some(items.clone());
    }
    if let Some(raw) = object.get("const") {
        node.const_value = Some(raw.clone());
    }
    if let Some(raw) = object.get("default") {
        node.default = Some(raw.clone());
    }

    Ok(())
}

pub(super) fn join_path(prefix: &str, segment: &str) -> String {
    if prefix.is_empty() {
        String::from(segment)
    } else {
        format!("{prefix}.{segment}")
    }
}

fn unsupported_message(key: &str) -> String {
    if key == "default" {
        String::from("`default` is only allowed on object properties")
    } else {
        format!("unsupported schema keyword `{key}`")
    }
}

fn is_generic(key: &str) -> bool {
    matches!(key, "type" | "enum" | "const" | "not")
}

fn is_type_specific(key: &str, kind: Option<SchemaType>) -> bool {
    match kind {
        Some(SchemaType::Object) => {
            matches!(key, "properties" | "required" | "additionalProperties")
        }
        Some(SchemaType::Array) => matches!(key, "items" | "minItems" | "maxItems"),
        Some(SchemaType::String) => matches!(
            key,
            "minLength" | "maxLength" | "forbiddenCharacters" | "forbidWhitespace"
        ),
        Some(SchemaType::Integer | SchemaType::Number) => matches!(key, "minimum" | "maximum"),
        Some(SchemaType::Boolean) | None => false,
    }
}
