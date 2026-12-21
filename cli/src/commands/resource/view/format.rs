use serde_json::Value;

/// Formats a JSON value for plain table output.
pub(crate) fn column_value(value: &Value) -> String {
    match *value {
        Value::Bool(flag) => flag.to_string(),
        Value::Number(ref number) => number.to_string(),
        Value::String(ref text) => text.clone(),
        Value::Null => String::from("-"),
        Value::Array(_) | Value::Object(_) => value.to_string(),
    }
}

/// Formats one named field of a resource object, falling back to `-`.
pub(crate) fn field_text(value: &Value, field: &str) -> String {
    value
        .get(field)
        .map_or_else(|| String::from("-"), column_value)
}
