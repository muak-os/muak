//! Read and delete handlers of the resource API.

use reconcile_core::key::Name;
use reconcile_store::store::{Precondition, Selector, Store};
use serde_json::{Map, Value};

use super::{Api, ListQuery, resource_key};
use crate::errors::ApiError;
use crate::wire;

pub(crate) fn delete<S: Store + Send>(
    api: &Api<S>,
    api_version: &str,
    plural: &str,
    name: &str,
    precondition: Precondition,
) -> Result<Value, ApiError> {
    let (definition, _codec) = api.resolve(api_version, plural)?;
    let key = resource_key(definition, name)?;
    api.store.delete(&key, precondition, api.now())?;

    wire::key_json(api.registry, &key)
}

pub(crate) fn get<S: Store + Send>(
    api: &Api<S>,
    api_version: &str,
    plural: &str,
    name: &str,
    columns: bool,
) -> Result<Value, ApiError> {
    let (definition, codec) = api.resolve(api_version, plural)?;
    let key = resource_key(definition, name)?;
    let view = api.store.get(&key)?.ok_or(ApiError::NotFound)?;

    wire::resource_json(definition, codec, &view, columns)
}

pub(crate) fn list<S: Store + Send>(
    api: &Api<S>,
    api_version: &str,
    plural: &str,
    query: ListQuery,
) -> Result<Value, ApiError> {
    let (definition, codec) = api.resolve(api_version, plural)?;
    if let Some(limit) = query.limit
        && (limit == 0 || limit > api.limits.max_list_limit)
    {
        return Err(ApiError::BadRequest {
            message: format!("limit must be between 1 and {}", api.limits.max_list_limit),
        });
    }
    let after = match query.continue_token {
        Some(token) => Some(Name::new(&token).map_err(|error| ApiError::BadRequest {
            message: error.to_string(),
        })?),
        None => None,
    };

    let result = api.store.list(definition.kind(), &Selector::all())?;
    let mut items = result
        .items
        .into_iter()
        .filter(|view| after.is_none_or(|after| view.key().name > after))
        .collect::<Vec<_>>();
    let continue_token = match query.limit {
        Some(limit) if items.len() > limit => {
            let last = items
                .iter()
                .take(limit)
                .next_back()
                .map(|view| view.key().name);
            items.truncate(limit);
            last.map(|name| name.as_str().to_owned())
        }
        _ => None,
    };
    let mut values = Vec::with_capacity(items.len());
    for view in &items {
        values.push(wire::resource_json(definition, codec, view, query.columns)?);
    }

    let mut object = Map::new();
    object.insert("items".to_owned(), Value::Array(values));
    object.insert(
        "resource_version".to_owned(),
        Value::from(result.resource_version.get()),
    );
    if let Some(token) = continue_token {
        object.insert("continue".to_owned(), Value::String(token));
    }

    Ok(Value::Object(object))
}
