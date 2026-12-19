//! Strict query string parsing for list, get, and write requests.

use reconcile_api::errors::ApiError;
use reconcile_api::types::{ListQuery, Precondition};

/// Parsed collection query result.
pub(crate) enum ListPlan {
    /// Paged list request.
    List(ListQuery),
    /// Watch stream from a raw resource version.
    Watch(u64),
}

/// Parses an empty query or returns a bad request error.
pub(crate) fn empty(query: Option<&str>) -> Result<(), ApiError> {
    let pairs = pairs(query)?;

    match pairs.first() {
        None => Ok(()),
        Some(&(key, _value)) => Err(bad(format!("query parameter not allowed: {key}"))),
    }
}

/// Parses a collection list or watch query.
pub(crate) fn list(query: Option<&str>) -> Result<ListPlan, ApiError> {
    let pairs = pairs(query)?;
    let mut watch = false;
    let mut from = None;
    let mut limit = None;
    let mut continue_token = None;
    let mut columns = false;
    for (key, value) in pairs {
        match key {
            "watch" => watch = flag(key, value)?,
            "from" => from = Some(number(key, value)?),
            "limit" => {
                let raw = number(key, value)?;
                limit = Some(usize::try_from(raw).map_err(|_error| invalid(key, value))?);
            }
            "continue" => continue_token = Some(value.to_owned()),
            "columns" => columns = flag(key, value)?,
            other => return Err(unknown(other)),
        }
    }
    if watch {
        if limit.is_some() || continue_token.is_some() || columns {
            return Err(bad(String::from(
                "watch cannot be combined with list parameters",
            )));
        }

        return Ok(ListPlan::Watch(from.unwrap_or(0)));
    }
    if from.is_some() {
        return Err(bad(String::from("from requires watch=1")));
    }

    Ok(ListPlan::List(ListQuery {
        limit,
        continue_token,
        columns,
    }))
}

/// Parses the optional `columns` flag for resource reads.
pub(crate) fn columns(query: Option<&str>) -> Result<bool, ApiError> {
    let pairs = pairs(query)?;
    let mut columns = false;
    for (key, value) in pairs {
        match key {
            "columns" => columns = flag(key, value)?,
            other => return Err(unknown(other)),
        }
    }

    Ok(columns)
}

/// Parses optional uid and resource version precondition pins for writes.
pub(crate) fn precondition(query: Option<&str>) -> Result<Precondition, ApiError> {
    let pairs = pairs(query)?;
    let mut uid = None;
    let mut resource_version = None;
    for (key, value) in pairs {
        match key {
            "uid" => uid = Some(number(key, value)?.into()),
            "resource_version" => resource_version = Some(number(key, value)?.into()),
            other => return Err(unknown(other)),
        }
    }

    Ok(Precondition::new(uid, resource_version))
}

/// Parses a strict unsigned decimal integer without signs or whitespace.
pub(crate) fn parse_u64(raw: &str) -> Option<u64> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    raw.parse::<u64>().ok()
}

fn pairs(query: Option<&str>) -> Result<Vec<(&str, &str)>, ApiError> {
    let Some(raw) = query else {
        return Ok(Vec::new());
    };
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let mut parsed = Vec::new();
    for part in raw.split('&') {
        let (key, value) = part
            .split_once('=')
            .ok_or_else(|| bad(format!("malformed query parameter: {part}")))?;
        if key.is_empty() {
            return Err(bad(String::from("empty query parameter name")));
        }
        if parsed.iter().any(|&(existing, _value)| existing == key) {
            return Err(bad(format!("duplicate query parameter: {key}")));
        }
        parsed.push((key, value));
    }

    Ok(parsed)
}

fn flag(key: &str, value: &str) -> Result<bool, ApiError> {
    if value == "1" {
        return Ok(true);
    }

    Err(invalid(key, value))
}

fn number(key: &str, value: &str) -> Result<u64, ApiError> {
    parse_u64(value).ok_or_else(|| invalid(key, value))
}

fn invalid(key: &str, value: &str) -> ApiError {
    bad(format!("invalid value for {key}: {value}"))
}

fn unknown(key: &str) -> ApiError {
    bad(format!("unknown query parameter: {key}"))
}

const fn bad(message: String) -> ApiError {
    ApiError::BadRequest { message }
}
