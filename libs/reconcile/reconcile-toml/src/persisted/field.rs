//! Shared snapshot field validation helpers.

use serde_json::{Map, Value};

use crate::failure::CodecError;

pub(super) fn reject_unknown(
    object: &Map<String, Value>,
    allowed: &[&str],
    base: &str,
) -> Result<(), CodecError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(CodecError::at(&join_path(base, key), "unknown field"));
        }
    }

    Ok(())
}

pub(super) fn required_string<'a>(
    object: &'a Map<String, Value>,
    field: &str,
    base: &str,
) -> Result<&'a str, CodecError> {
    let path = join_path(base, field);
    let Some(raw) = object.get(field) else {
        return Err(CodecError::at(&path, "missing field"));
    };
    let Some(text) = raw.as_str() else {
        return Err(CodecError::at(&path, "expected a string"));
    };

    Ok(text)
}

pub(super) fn required_nonempty_string<'a>(
    object: &'a Map<String, Value>,
    field: &str,
    base: &str,
) -> Result<&'a str, CodecError> {
    let text = required_string(object, field, base)?;
    if text.is_empty() {
        return Err(CodecError::at(
            &join_path(base, field),
            "must be a non-empty string",
        ));
    }

    Ok(text)
}

pub(super) fn required_counter(
    object: &Map<String, Value>,
    field: &str,
    base: &str,
) -> Result<u64, CodecError> {
    let path = join_path(base, field);
    let Some(raw) = object.get(field) else {
        return Err(CodecError::at(&path, "missing field"));
    };

    validate_counter(raw, &path)
}

pub(super) fn validate_counter(value: &Value, path: &str) -> Result<u64, CodecError> {
    let Some(number) = value.as_number() else {
        return Err(CodecError::at(path, "expected a non-negative integer"));
    };
    if let Some(unsigned) = number.as_u64() {
        return Ok(unsigned);
    }
    if let Some(signed) = number.as_i64()
        && signed >= 0
    {
        return Ok(u64::try_from(signed).unwrap_or_default());
    }

    Err(CodecError::at(path, "expected a non-negative integer"))
}

pub(super) fn required_object(
    object: &Map<String, Value>,
    field: &str,
    base: &str,
) -> Result<(), CodecError> {
    let path = join_path(base, field);
    let Some(raw) = object.get(field) else {
        return Err(CodecError::at(&path, "missing field"));
    };
    if raw.as_object().is_none() {
        return Err(CodecError::at(&path, "expected an object"));
    }

    Ok(())
}

pub(super) fn join_path(base: &str, field: &str) -> String {
    if base.is_empty() {
        String::from(field)
    } else {
        format!("{base}.{field}")
    }
}
