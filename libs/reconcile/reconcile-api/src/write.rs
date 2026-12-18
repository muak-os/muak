//! Write handlers for apply, status, finalizers, and delete.

use reconcile_core::definition::Definition;
use reconcile_core::name::Name;
use reconcile_store::failure::StoreError;
use reconcile_store::types::{Precondition, ResourceTarget};
use serde_json::Value;

use crate::api::{Api, resource_name};
use crate::errors::ApiError;
use crate::{parse, wire};

/// Dispatches one apply request by content type.
pub(crate) fn apply(api: &Api, content_type: Option<&str>, body: &[u8]) -> Result<Value, ApiError> {
    crate::apply::run(api, content_type, body)
}

/// Replaces one resource status and returns its new resource version.
pub(crate) fn update_status(
    api: &Api,
    api_version: &str,
    collection: &str,
    name: &str,
    precondition: Precondition,
    body: &[u8],
) -> Result<Value, ApiError> {
    api.check_body_size(body)?;
    let definition = api.resolve(api_version, collection)?;
    let name = resource_name(name)?;
    let parsed = parse::status(body)?;
    let target = ResourceTarget::new(
        definition.api_version.as_str(),
        definition.kind.as_str(),
        &name,
    );
    let mut store = api.lock()?;
    let mut persist = |snapshot: &Value| api.save(snapshot);
    let version = store
        .update_status(
            target,
            precondition,
            parsed.observed_generation,
            &parsed.status,
            api.now(),
            &mut persist,
        )
        .map_err(|error| document_error(error, definition, &name))?;

    Ok(wire::status_result(version))
}

/// Replaces one resource finalizer list and returns its key with resource version.
pub(crate) fn update_finalizers(
    api: &Api,
    api_version: &str,
    collection: &str,
    name: &str,
    precondition: Precondition,
    body: &[u8],
) -> Result<Value, ApiError> {
    api.check_body_size(body)?;
    let definition = api.resolve(api_version, collection)?;
    let name = resource_name(name)?;
    let parsed = parse::finalizers(body)?;
    let target = ResourceTarget::new(
        definition.api_version.as_str(),
        definition.kind.as_str(),
        &name,
    );
    let mut store = api.lock()?;
    let mut persist = |snapshot: &Value| api.save(snapshot);
    let result = store
        .update_finalizers(
            target,
            precondition,
            parsed.finalizers,
            api.now(),
            &mut persist,
        )
        .map_err(|error| document_error(error, definition, &name))?;

    Ok(wire::finalizer_result(&result))
}

/// Requests deletion of one resource and returns its identity object.
pub(crate) fn delete(
    api: &Api,
    api_version: &str,
    collection: &str,
    name: &str,
    precondition: Precondition,
) -> Result<Value, ApiError> {
    let definition = api.resolve(api_version, collection)?;
    let name = resource_name(name)?;
    let target = ResourceTarget::new(
        definition.api_version.as_str(),
        definition.kind.as_str(),
        &name,
    );
    let mut store = api.lock()?;
    let mut persist = |snapshot: &Value| api.save(snapshot);
    let result = store.delete(target, precondition, api.now(), &mut persist)?;

    Ok(wire::key_json(&result.key))
}

fn document_error(error: StoreError, definition: &Definition, name: &Name) -> ApiError {
    match error {
        StoreError::Invalid(errors) => ApiError::Invalid {
            document: Some(format!("{} {name}", definition.kind)),
            errors,
        },
        other @ (StoreError::NotFound
        | StoreError::Conflict { .. }
        | StoreError::Duplicate(_)
        | StoreError::UnknownKind { .. }
        | StoreError::UnknownApiVersion { .. }
        | StoreError::NoStatusSubresource
        | StoreError::StaleObservedGeneration { .. }
        | StoreError::AheadOfGeneration { .. }
        | StoreError::InvalidLimit(_)
        | StoreError::Gone
        | StoreError::InvalidSnapshot { .. }
        | StoreError::Persistence(_)) => ApiError::from(other),
    }
}
