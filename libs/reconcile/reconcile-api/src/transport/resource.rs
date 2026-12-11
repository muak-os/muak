//! Mapping between stored resources and JSON wire types.

use core::any::TypeId;

use reconcile_core::definition::Definition;
use reconcile_core::key::{DEFAULT_NAMESPACE, Key, Name};
use reconcile_core::meta::{Generation, Timestamp};
use reconcile_core::registry::Registry;
use reconcile_core::text::{FieldPath, Reason};
use reconcile_store::document::Document;
use reconcile_store::updates::StatusUpdate;
use reconcile_store::views::ResourceView;

use crate::errors::ApiError;
use crate::specs::{SpecJson, StatusJson};
use crate::wire::{DocumentJson, OwnerRefJson, ResourceJson, StatusUpdateJson};

pub(super) fn view(
    definition: &Definition,
    specs: &'static [&'static dyn SpecJson],
    statuses: &'static [&'static dyn StatusJson],
    view: &ResourceView,
) -> Result<ResourceJson, ApiError> {
    let meta = view.meta();
    let spec = spec_json(specs, definition.spec_type)?.encode(view.spec())?;
    let status = status_json(statuses, definition.status_type)?.encode(view.status())?;

    Ok(ResourceJson {
        api_version: definition.api_version.as_str().to_owned(),
        namespace: meta.key.namespace.as_str().to_owned(),
        kind: meta.key.kind.as_str().to_owned(),
        name: meta.key.name.as_str().to_owned(),
        uid: meta.uid.get(),
        generation: meta.generation.get(),
        resource_version: meta.resource_version.get(),
        observed_generation: meta.observed_generation.get(),
        deletion_timestamp: meta.deletion_timestamp.map(Timestamp::get),
        finalizers: meta.finalizers.iter().map(str::to_owned).collect(),
        owner_refs: meta
            .owner_refs
            .iter()
            .map(|owner| OwnerRefJson {
                uid: owner.uid.get(),
                kind: owner.kind.as_str().to_owned(),
                name: owner.name.as_str().to_owned(),
            })
            .collect(),
        created_at: meta.created_at.get(),
        updated_at: meta.updated_at.get(),
        spec,
        status,
    })
}

pub(super) fn document(
    document: &DocumentJson,
    definition: &Definition,
    specs: &'static [&'static dyn SpecJson],
) -> Result<Document, ApiError> {
    if document.kind != definition.kind.as_str() {
        return Err(invalid("kind", "KindMismatch"));
    }

    if definition.api_version.as_str() != document.api_version {
        return Err(invalid("api_version", "UnknownApiVersion"));
    }

    Ok(Document {
        api_version: definition.api_version,
        kind: definition.kind,
        name: name(&document.name)?,
        spec: spec_json(specs, definition.spec_type)?.decode(&document.spec)?,
    })
}

pub(super) fn status(
    update: &StatusUpdateJson,
    definition: &Definition,
    statuses: &'static [&'static dyn StatusJson],
) -> Result<StatusUpdate, ApiError> {
    Ok(StatusUpdate {
        observed_generation: Generation::new(update.observed_generation),
        status: status_json(statuses, definition.status_type)?.decode(&update.status)?,
    })
}

pub(super) fn finalizer(
    finalizer: &str,
    finalizers: &'static [&'static str],
) -> Result<&'static str, ApiError> {
    finalizers
        .iter()
        .copied()
        .find(|known| *known == finalizer)
        .ok_or_else(|| invalid("finalizer", "UnknownFinalizer"))
}

pub(super) fn definition(
    registry: Registry,
    plural: &str,
) -> Result<&'static Definition, ApiError> {
    registry.by_name(plural).ok_or(ApiError::NotFound)
}

pub(super) fn name(value: &str) -> Result<Name, ApiError> {
    Name::new(value).map_err(|_error| invalid("name", "InvalidName"))
}

pub(super) fn key(definition: &Definition, value: &str) -> Result<Key, ApiError> {
    Ok(Key::new(DEFAULT_NAMESPACE, definition.kind, name(value)?))
}

pub(super) fn spec_json(
    specs: &'static [&'static dyn SpecJson],
    type_id: TypeId,
) -> Result<&'static dyn SpecJson, ApiError> {
    specs
        .iter()
        .copied()
        .find(|spec| spec.type_id() == type_id)
        .ok_or(ApiError::Internal)
}

pub(super) fn status_json(
    statuses: &'static [&'static dyn StatusJson],
    type_id: TypeId,
) -> Result<&'static dyn StatusJson, ApiError> {
    statuses
        .iter()
        .copied()
        .find(|status| status.type_id() == type_id)
        .ok_or(ApiError::Internal)
}

const fn invalid(field: &'static str, reason: &'static str) -> ApiError {
    ApiError::Invalid {
        field: FieldPath::new(field),
        reason: Reason::new(reason),
    }
}
