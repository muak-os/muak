//! Type-specific schema constraint parsers.

use serde_json::{Map, Value};

use super::bounds::{check_bounds, parse_optional_count, parse_optional_number};
use super::constraints::join_path;
use super::node::Node;
use crate::failure::SchemaError;
use crate::number;

pub(super) fn parse_object_constraints(
    object: &Map<String, Value>,
    prefix: &str,
    node: &mut Node,
) -> Result<(), SchemaError> {
    if let Some(raw) = object.get("required") {
        parse_required(raw, prefix, node)?;
    }
    if let Some(raw) = object.get("additionalProperties") {
        let path = join_path(prefix, "additionalProperties");
        let Some(value) = raw.as_bool() else {
            return Err(SchemaError::new(
                path,
                "`additionalProperties` must be a boolean",
            ));
        };
        node.additional_properties = value;
    }

    Ok(())
}

pub(super) fn parse_array_constraints(
    object: &Map<String, Value>,
    prefix: &str,
    node: &mut Node,
) -> Result<(), SchemaError> {
    node.min_items = parse_optional_count(object, prefix, "minItems")?;
    node.max_items = parse_optional_count(object, prefix, "maxItems")?;
    check_bounds(
        prefix,
        "minItems",
        "maxItems",
        node.min_items,
        node.max_items,
    )?;

    Ok(())
}

pub(super) fn parse_string_constraints(
    object: &Map<String, Value>,
    prefix: &str,
    node: &mut Node,
) -> Result<(), SchemaError> {
    node.min_length = parse_optional_count(object, prefix, "minLength")?;
    node.max_length = parse_optional_count(object, prefix, "maxLength")?;
    check_bounds(
        prefix,
        "minLength",
        "maxLength",
        node.min_length,
        node.max_length,
    )?;
    if let Some(raw) = object.get("forbiddenCharacters") {
        let path = join_path(prefix, "forbiddenCharacters");
        let Some(value) = raw.as_str() else {
            return Err(SchemaError::new(
                path,
                "`forbiddenCharacters` must be a string",
            ));
        };
        node.forbidden_characters = Some(String::from(value));
    }
    if let Some(raw) = object.get("forbidWhitespace") {
        let path = join_path(prefix, "forbidWhitespace");
        let Some(value) = raw.as_bool() else {
            return Err(SchemaError::new(
                path,
                "`forbidWhitespace` must be a boolean",
            ));
        };
        node.forbid_whitespace = value;
    }

    Ok(())
}

pub(super) fn parse_number_constraints(
    object: &Map<String, Value>,
    prefix: &str,
    node: &mut Node,
) -> Result<(), SchemaError> {
    node.minimum = parse_optional_number(object, prefix, "minimum")?;
    node.maximum = parse_optional_number(object, prefix, "maximum")?;
    if let (Some(minimum), Some(maximum)) = (node.minimum.as_ref(), node.maximum.as_ref()) {
        let ordered = number::compare(minimum, maximum)
            .is_some_and(|ordering| ordering != core::cmp::Ordering::Greater);
        if !ordered {
            return Err(SchemaError::new(
                join_path(prefix, "maximum"),
                "`maximum` must be greater than or equal to `minimum`",
            ));
        }
    }

    Ok(())
}

fn parse_required(raw: &Value, prefix: &str, node: &mut Node) -> Result<(), SchemaError> {
    let path = join_path(prefix, "required");
    let Some(items) = raw.as_array() else {
        return Err(SchemaError::new(
            path,
            "`required` must be an array of strings",
        ));
    };
    for (index, item) in items.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        let Some(name) = item.as_str() else {
            return Err(SchemaError::new(
                item_path,
                "`required` entries must be non-empty strings",
            ));
        };
        if name.is_empty() {
            return Err(SchemaError::new(
                item_path,
                "`required` entries must be non-empty strings",
            ));
        }
        if node.required.iter().any(|existing| existing == name) {
            return Err(SchemaError::new(
                item_path,
                format!("duplicate required property `{name}`"),
            ));
        }
        node.required.push(String::from(name));
    }

    Ok(())
}
