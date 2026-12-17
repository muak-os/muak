//! Shared numeric and count bound parsers for schema keywords.

use super::constraints::join_path;
use crate::failure::SchemaError;
use crate::value::{Number, Object};

pub(super) fn parse_optional_count(
    object: &Object,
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
            alloc::format!("`{keyword}` must be a non-negative integer"),
        ));
    };
    let value = match number {
        Number::Signed(value) => usize::try_from(value).ok(),
        Number::Unsigned(value) => usize::try_from(value).ok(),
        Number::Float(_) => None,
    };
    let Some(value) = value else {
        return Err(SchemaError::new(
            path,
            alloc::format!("`{keyword}` must be a non-negative integer"),
        ));
    };

    Ok(Some(value))
}

pub(super) fn parse_optional_number(
    object: &Object,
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
            alloc::format!("`{keyword}` must be a number"),
        ));
    };
    if !number.is_finite() {
        return Err(SchemaError::new(path, "number must be finite"));
    }

    Ok(Some(number))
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
            alloc::format!("`{max_keyword}` must be greater than or equal to `{min_keyword}`"),
        ));
    }

    Ok(())
}
