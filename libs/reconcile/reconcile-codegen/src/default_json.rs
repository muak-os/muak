//! JSON value expressions for additionalProperties defaults.

use serde_json::{Map, Number, Value};

use crate::error::{CodegenError, Location};
use crate::{context, literal};

/// Renders a `serde_json` value expression from a JSON value.
pub(crate) fn expression(
    kind: &str,
    value: &Value,
    location: &Location<'_>,
) -> Result<String, CodegenError> {
    match *value {
        Value::Null => Ok(String::from("serde_json::Value::Null")),
        Value::Bool(flag) => Ok(format!("serde_json::Value::Bool({flag})")),
        Value::Number(ref number) => number_expression(kind, number, location),
        Value::String(ref text) => Ok(format!(
            "serde_json::Value::String(String::from({}))",
            literal::string(text)
        )),
        Value::Array(ref items) => array_expression(kind, items, location),
        Value::Object(ref entries) => object_expression(kind, entries, location),
    }
}

fn number_expression(
    kind: &str,
    number: &Number,
    location: &Location<'_>,
) -> Result<String, CodegenError> {
    if let Some(signed) = number.as_i64() {
        if signed == i64::MIN {
            return Ok(String::from("serde_json::Value::from(i64::MIN)"));
        }
        return Ok(format!("serde_json::Value::from({signed}i64)"));
    }
    if let Some(unsigned) = number.as_u64() {
        return Ok(format!("serde_json::Value::from({unsigned}u64)"));
    }
    if let Some(float) = number.as_f64() {
        if !float.is_finite() {
            return Err(CodegenError::unsupported(
                kind,
                location,
                "default number must be finite",
            ));
        }
        return Ok(format!(
            "serde_json::Value::from({}_f64)",
            literal::float(float)
        ));
    }

    Err(CodegenError::unsupported(
        kind,
        location,
        "unsupported numeric default value",
    ))
}

fn array_expression(
    kind: &str,
    items: &[Value],
    location: &Location<'_>,
) -> Result<String, CodegenError> {
    let mut expressions = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let path = context::index(location.path, index);
        let item_location = Location {
            section: location.section,
            path: &path,
        };
        expressions.push(expression(kind, item, &item_location)?);
    }

    Ok(format!(
        "serde_json::Value::Array(vec![{}])",
        expressions.join(", ")
    ))
}

fn object_expression(
    kind: &str,
    entries: &Map<String, Value>,
    location: &Location<'_>,
) -> Result<String, CodegenError> {
    let mut fields = Vec::with_capacity(entries.len());
    for (key, item) in entries {
        let path = context::join(location.path, key);
        let item_location = Location {
            section: location.section,
            path: &path,
        };
        let item_expression = expression(kind, item, &item_location)?;
        fields.push(format!(
            "(String::from({}), {item_expression})",
            literal::string(key)
        ));
    }
    if fields.is_empty() {
        Ok(String::from(
            "serde_json::Value::Object(serde_json::Map::new())",
        ))
    } else {
        Ok(format!(
            "serde_json::Value::Object([{}].into_iter().collect())",
            fields.join(", ")
        ))
    }
}
