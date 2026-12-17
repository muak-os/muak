//! Write handlers of the resource API.

use reconcile_store::store::{Precondition, Store};
use serde_json::{Map, Value};

use super::{Api, resource_key};
use crate::errors::ApiError;
use crate::{request, wire};

pub(crate) fn apply<S: Store + Send>(api: &Api<S>, body: &[u8]) -> Result<Value, ApiError> {
    check_body_size(api, body)?;
    let documents = request::parse_apply(body, api.registry, api.codecs)?;
    let result = api.store.apply(&documents, api.now())?;

    wire::apply_result_json(api.registry, &result)
}

pub(crate) fn update_status<S: Store + Send>(
    api: &Api<S>,
    api_version: &str,
    plural: &str,
    name: &str,
    precondition: Precondition,
    body: &[u8],
) -> Result<Value, ApiError> {
    check_body_size(api, body)?;
    let (definition, codec) = api.resolve(api_version, plural)?;
    let key = resource_key(definition, name)?;
    let update = request::parse_status(body, definition, codec, key.name)?;
    let version = api
        .store
        .update_status(&key, update, precondition, api.now())?;

    let mut object = Map::new();
    object.insert("resource_version".to_owned(), Value::from(version.get()));

    Ok(Value::Object(object))
}

const fn check_body_size<S>(api: &Api<S>, body: &[u8]) -> Result<(), ApiError> {
    if body.len() > api.limits.max_body_bytes {
        return Err(ApiError::RequestTooLarge);
    }

    Ok(())
}
