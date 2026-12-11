//! CRUD handlers of the resource API.

use hyper::{Response, StatusCode};
use reconcile_core::definition::Definition;
use reconcile_store::store::{Precondition, Selector, Store};

use super::response::{self, Body};
use super::{Api, resource};
use crate::api::ResourceService as _;
use crate::errors::ApiError;
use crate::wire::{ApplyResultJson, DocumentJson, FinalizerJson, StatusUpdateJson, VersionJson};

pub(super) fn apply<S: Store + Send + 'static>(
    api: &Api<S>,
    definition: &Definition,
    documents: &[DocumentJson],
) -> Result<Response<Body>, ApiError> {
    let documents = documents
        .iter()
        .map(|document| resource::document(document, definition, api.specs))
        .collect::<Result<Vec<_>, _>>()?;
    let result = api.service.apply(&documents, api.now.timestamp())?;

    response::json(StatusCode::OK, &ApplyResultJson::from(result))
}

pub(super) fn add_finalizer<S: Store + Send + 'static>(
    api: &Api<S>,
    definition: &Definition,
    name: &str,
    request: FinalizerJson,
) -> Result<Response<Body>, ApiError> {
    let finalizer = resource::finalizer(&request.finalizer, api.finalizers)?;
    let written = api.service.add_finalizer(
        &resource::key(definition, name)?,
        finalizer,
        Precondition::from(request.precondition),
        api.now.timestamp(),
    )?;

    response::json(StatusCode::OK, &VersionJson::from(written))
}

pub(super) fn delete<S: Store + Send + 'static>(
    api: &Api<S>,
    definition: &Definition,
    name: &str,
) -> Result<Response<Body>, ApiError> {
    api.service.delete(
        &resource::key(definition, name)?,
        Precondition::default(),
        api.now.timestamp(),
    )?;

    Ok(response::empty(StatusCode::NO_CONTENT))
}

pub(super) fn get<S: Store + Send + 'static>(
    api: &Api<S>,
    definition: &Definition,
    name: &str,
) -> Result<Response<Body>, ApiError> {
    let view = api.service.get(&resource::key(definition, name)?)?;
    let view = resource::view(definition, api.specs, api.statuses, &view)?;

    response::json(StatusCode::OK, &view)
}

pub(super) fn list<S: Store + Send + 'static>(
    api: &Api<S>,
    definition: &Definition,
) -> Result<Response<Body>, ApiError> {
    let views = api.service.list(definition.kind, &Selector::all())?;
    let resources = views
        .iter()
        .map(|view| resource::view(definition, api.specs, api.statuses, view))
        .collect::<Result<Vec<_>, _>>()?;

    response::json(StatusCode::OK, &resources)
}

pub(super) fn remove_finalizer<S: Store + Send + 'static>(
    api: &Api<S>,
    definition: &Definition,
    name: &str,
    finalizer: &str,
) -> Result<Response<Body>, ApiError> {
    let finalizer = resource::finalizer(finalizer, api.finalizers)?;
    let written = api.service.remove_finalizer(
        &resource::key(definition, name)?,
        finalizer,
        Precondition::default(),
        api.now.timestamp(),
    )?;

    response::json(StatusCode::OK, &VersionJson::from(written))
}

pub(super) fn update_status<S: Store + Send + 'static>(
    api: &Api<S>,
    definition: &Definition,
    name: &str,
    update: &StatusUpdateJson,
) -> Result<Response<Body>, ApiError> {
    let status = resource::status(update, definition, api.statuses)?;
    let written = api.service.update_status(
        &resource::key(definition, name)?,
        status,
        Precondition::default(),
        api.now.timestamp(),
    )?;

    response::json(StatusCode::OK, &VersionJson::from(written))
}
