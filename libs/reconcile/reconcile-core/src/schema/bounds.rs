//! Shared numeric and count bound parsers for schema keywords.

use serde_json::{Map, Number, Value};

use super::constraints::join_path;
use crate::failure::SchemaError;

pub(super) fn parse_optional_count(
    object: &Map<String, Value>,
    prefix: &str,
    keyword: &str,
) -> Result<Option<usize>, SchemaError> {
    let Some(raw) = object.get(keyword) else {
        return Ok(None);
    };
    let path = join_path(prefix, keyword);
    let Some(number) = raw.as_number() else {
        return Err(SchemaError::new(
            path,
            format!("`{keyword}` must be a non-negative integer"),
        ));
    };
    let value = if let Some(value) = number.as_i64() {
        usize::try_from(value).ok()
    } else if let Some(value) = number.as_u64() {
        usize::try_from(value).ok()
    } else {
        None
    };
    let Some(value) = value else {
        return Err(SchemaError::new(
            path,
            format!("`{keyword}` must be a non-negative integer"),
        ));
    };

    Ok(Some(value))
}

pub(super) fn parse_optional_number(
    object: &Map<String, Value>,
    prefix: &str,
    keyword: &str,
) -> Result<Option<Number>, SchemaError> {
    let Some(raw) = object.get(keyword) else {
        return Ok(None);
    };
    let path = join_path(prefix, keyword);
    let Some(number) = raw.as_number() else {
        return Err(SchemaError::new(
            path,
            format!("`{keyword}` must be a number"),
        ));
    };

    Ok(Some(number.clone()))
}

pub(super) fn check_bounds(
    prefix: &str,
    min_keyword: &str,
    max_keyword: &str,
    minimum: Option<usize>,
    maximum: Option<usize>,
) -> Result<(), SchemaError> {
    if let (Some(minimum), Some(maximum)) = (minimum, maximum)
        && minimum > maximum
    {
        return Err(SchemaError::new(
            join_path(prefix, max_keyword),
            format!("`{max_keyword}` must be greater than or equal to `{min_keyword}`"),
        ));
    }

    Ok(())
}
