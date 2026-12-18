//! Array default value expressions for generated code.

use serde_json::{Map, Value};

use crate::error::{CodegenError, Location};
use crate::{context, default_value};

/// Renders an array default expression.
pub(crate) fn expression(
    kind: &str,
    object: &Map<String, Value>,
    value: &Value,
    hint: &str,
    location: &Location<'_>,
) -> Result<String, CodegenError> {
    let Some(items) = value.as_array() else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "default value must be an array",
        ));
    };
    let Some(item_schema) = object.get("items") else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "array schema requires `items`",
        ));
    };
    if items.is_empty() {
        return Ok(String::from("Vec::new()"));
    }
    let item_is_array = item_schema
        .as_object()
        .and_then(|node| node.get("type"))
        .and_then(Value::as_str)
        == Some("array");
    let item_hint = if item_is_array {
        format!("{hint}Item")
    } else {
        hint.to_owned()
    };
    let mut expressions = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let path = context::index(location.path, index);
        let item_location = Location {
            section: location.section,
            path: &path,
        };
        expressions.push(default_value::expression(
            kind,
            item_schema,
            item,
            &item_hint,
            &item_location,
        )?);
    }

    Ok(format!("vec![{}]", expressions.join(", ")))
}
