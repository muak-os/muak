//! Read handlers for individual resources and paged lists.

use reconcile_core::name::Name;
use serde_json::{Map, Value};

use crate::api::{Api, resource_name};
use crate::errors::ApiError;
use crate::types::ListQuery;
use crate::wire;

/// Returns one resource object optionally with computed print columns.
pub(crate) fn get(
    api: &Api,
    api_version: &str,
    collection: &str,
    name: &str,
    columns: bool,
) -> Result<Value, ApiError> {
    let definition = api.resolve(api_version, collection)?;
    let name = resource_name(name)?;
    let store = api.lock()?;
    let view = store.get(
        definition.api_version.as_str(),
        definition.plural.as_str(),
        &name,
    )?;

    Ok(wire::resource(definition, view.key, view.resource, columns))
}

/// Lists one kind in name order with optional paging and columns.
pub(crate) fn list(
    api: &Api,
    api_version: &str,
    collection: &str,
    query: ListQuery,
) -> Result<Value, ApiError> {
    let definition = api.resolve(api_version, collection)?;
    let max_limit = api.limits().max_list_limit;
    if let Some(limit) = query.limit
        && (limit == 0 || limit > max_limit)
    {
        return Err(ApiError::BadRequest {
            message: format!("limit must be between 1 and {max_limit}"),
        });
    }
    let continue_token = match query.continue_token {
        Some(token) => Some(Name::new(&token).map_err(|error| ApiError::BadRequest {
            message: error.to_string(),
        })?),
        None => None,
    };
    let store = api.lock()?;
    let result = store.list(
        definition.api_version.as_str(),
        definition.plural.as_str(),
        query.limit,
        continue_token.as_ref(),
    )?;
    let mut items = Vec::with_capacity(result.items.len());
    for view in &result.items {
        items.push(wire::resource(
            definition,
            view.key,
            view.resource,
            query.columns,
        ));
    }
    let mut object = Map::new();
    object.insert(String::from("items"), Value::Array(items));
    object.insert(
        String::from("resource_version"),
        Value::from(result.resource_version.get()),
    );
    if let Some(token) = result.continue_token {
        object.insert(String::from("continue"), Value::String(token.into_string()));
    }

    Ok(Value::Object(object))
}
