//! Strict query parameter parsing for every route.

use reconcile_api::api::ListQuery;
use reconcile_api::errors::ApiError;
use reconcile_core::meta::{ResourceVersion, Uid};
use reconcile_store::store::Precondition;

pub(crate) enum Collection {
    List(ListQuery),
    Watch(ResourceVersion),
}

#[derive(Default)]
struct Params<'a> {
    watch: Option<bool>,
    from: Option<u64>,
    limit: Option<usize>,
    continue_token: Option<&'a str>,
    columns: Option<bool>,
    uid: Option<u64>,
    resource_version: Option<u64>,
}

pub(crate) fn collection(query: Option<&str>) -> Result<Collection, ApiError> {
    let params = parse(query)?;
    if params.watch.is_some() {
        if params.limit.is_some()
            || params.continue_token.is_some()
            || params.columns.is_some()
            || params.uid.is_some()
            || params.resource_version.is_some()
        {
            return Err(bad("watch accepts only watch and from"));
        }

        return Ok(Collection::Watch(ResourceVersion::new(
            params.from.unwrap_or_default(),
        )));
    }
    if params.uid.is_some() || params.resource_version.is_some() || params.from.is_some() {
        return Err(bad("list accepts only limit, continue and columns"));
    }

    Ok(Collection::List(ListQuery {
        limit: params.limit,
        continue_token: params.continue_token.map(str::to_owned),
        columns: params.columns.unwrap_or(false),
    }))
}

pub(crate) fn columns(query: Option<&str>) -> Result<bool, ApiError> {
    let params = parse(query)?;
    if params.watch.is_some()
        || params.from.is_some()
        || params.limit.is_some()
        || params.continue_token.is_some()
        || params.uid.is_some()
        || params.resource_version.is_some()
    {
        return Err(bad("get accepts only columns"));
    }

    Ok(params.columns.unwrap_or(false))
}

pub(crate) fn precondition(query: Option<&str>) -> Result<Precondition, ApiError> {
    let params = parse(query)?;
    if params.watch.is_some()
        || params.from.is_some()
        || params.limit.is_some()
        || params.continue_token.is_some()
        || params.columns.is_some()
    {
        return Err(bad("write accepts only uid and resource_version"));
    }

    Ok(Precondition {
        uid: params.uid.map(Uid::new),
        resource_version: params.resource_version.map(ResourceVersion::new),
    })
}

fn parse(query: Option<&str>) -> Result<Params<'_>, ApiError> {
    let mut params = Params::default();
    let Some(query) = query else {
        return Ok(params);
    };
    if query.is_empty() {
        return Ok(params);
    }
    for segment in query.split('&') {
        let Some((key, value)) = segment.split_once('=') else {
            return Err(bad(format!("malformed query parameter {segment}")));
        };
        match key {
            "watch" => {
                params.watch = Some(flag(key, value, params.watch.is_some())?);
            }
            "columns" => {
                params.columns = Some(flag(key, value, params.columns.is_some())?);
            }
            "from" => params.from = Some(number(key, value, params.from.is_some())?),
            "limit" => params.limit = Some(count(key, value, params.limit.is_some())?),
            "uid" => params.uid = Some(number(key, value, params.uid.is_some())?),
            "resource_version" => {
                let duplicate = params.resource_version.is_some();
                params.resource_version = Some(number(key, value, duplicate)?);
            }
            "continue" => {
                params.continue_token = Some(text(key, value, params.continue_token.is_some())?);
            }
            _ => return Err(bad(format!("unknown query parameter {key}"))),
        }
    }

    Ok(params)
}

fn flag(key: &str, value: &str, duplicate: bool) -> Result<bool, ApiError> {
    insert(key, value, duplicate, |value| {
        (value == "1").then_some(true)
    })
}

fn number(key: &str, value: &str, duplicate: bool) -> Result<u64, ApiError> {
    insert(key, value, duplicate, |value| value.parse::<u64>().ok())
}

fn count(key: &str, value: &str, duplicate: bool) -> Result<usize, ApiError> {
    insert(key, value, duplicate, |value| value.parse::<usize>().ok())
}

fn text<'a>(key: &str, value: &'a str, duplicate: bool) -> Result<&'a str, ApiError> {
    if duplicate {
        return Err(bad(format!("duplicate query parameter {key}")));
    }

    Ok(value)
}

fn insert<T>(
    key: &str,
    value: &str,
    duplicate: bool,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Result<T, ApiError> {
    if duplicate {
        return Err(bad(format!("duplicate query parameter {key}")));
    }
    parse(value).ok_or_else(|| bad(format!("invalid value for query parameter {key}")))
}

fn bad(message: impl Into<String>) -> ApiError {
    ApiError::BadRequest {
        message: message.into(),
    }
}
