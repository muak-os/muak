//! Finalizer updates and delete requests with deletion timestamp handshakes.

use reconcile_core::failure::ValidationErrors;
use reconcile_core::meta::{Resource, ResourceKey, Timestamp};
use reconcile_core::text::{FieldPath, Reason};
use serde_json::Value;

use super::commit::{self, Pending};
use super::{Store, support};
use crate::events::WatchEvent;
use crate::failure::{PersistError, StoreError};
use crate::types::{
    DeleteResult, FinalizerResult, MAX_FINALIZERS, Precondition, ResourceSnapshot, ResourceTarget,
};

pub(super) fn update<F>(
    store: &mut Store,
    target: ResourceTarget<'_>,
    precondition: Precondition,
    finalizers: Vec<String>,
    now: Timestamp,
    persist: &mut F,
) -> Result<FinalizerResult, StoreError>
where
    F: FnMut(&Value) -> Result<(), PersistError> + ?Sized,
{
    let definition = support::definition_for_kind(store, target.api_version, target.kind)?;
    let key = support::key_for(definition, target.name);
    let Some(existing) = store.resources.get(&key) else {
        return Err(StoreError::NotFound);
    };
    support::check_precondition(precondition, &existing.meta)?;
    validate_finalizers(&finalizers)?;
    if existing.meta.finalizers == finalizers {
        return Ok(FinalizerResult {
            key,
            resource_version: existing.meta.resource_version,
            deleted: false,
        });
    }
    let mut resource = existing.clone();
    let mut pending = Pending::new(store.resource_version, store.next_uid);
    let resource_version = pending.bump_version();
    let deleting = resource.meta.deletion_timestamp.is_some() && finalizers.is_empty();
    resource.meta.finalizers = finalizers;
    resource.meta.resource_version = resource_version;
    resource.meta.updated_at = now;
    if deleting {
        let event = WatchEvent::Deleted(snapshot(&key, &resource));
        pending.remove(key.clone(), event);
    } else {
        let event = WatchEvent::Modified(snapshot(&key, &resource));
        pending.upsert(key.clone(), resource, event);
    }
    commit::run(store, pending, persist)?;

    Ok(FinalizerResult {
        key,
        resource_version,
        deleted: deleting,
    })
}

pub(super) fn delete<F>(
    store: &mut Store,
    target: ResourceTarget<'_>,
    precondition: Precondition,
    now: Timestamp,
    persist: &mut F,
) -> Result<DeleteResult, StoreError>
where
    F: FnMut(&Value) -> Result<(), PersistError> + ?Sized,
{
    let definition = support::definition_for_kind(store, target.api_version, target.kind)?;
    let key = support::key_for(definition, target.name);
    let Some(existing) = store.resources.get(&key) else {
        return Err(StoreError::NotFound);
    };
    support::check_precondition(precondition, &existing.meta)?;
    if existing.meta.deletion_timestamp.is_some() {
        return Ok(DeleteResult {
            key,
            resource_version: existing.meta.resource_version,
            deleted: false,
        });
    }
    let mut resource = existing.clone();
    let mut pending = Pending::new(store.resource_version, store.next_uid);
    let resource_version = pending.bump_version();
    resource.meta.resource_version = resource_version;
    resource.meta.updated_at = now;
    let immediate = resource.meta.finalizers.is_empty();
    if immediate {
        let event = WatchEvent::Deleted(snapshot(&key, &resource));
        pending.remove(key.clone(), event);
    } else {
        resource.meta.deletion_timestamp = Some(now);
        let event = WatchEvent::Modified(snapshot(&key, &resource));
        pending.upsert(key.clone(), resource, event);
    }
    commit::run(store, pending, persist)?;

    Ok(DeleteResult {
        key,
        resource_version,
        deleted: immediate,
    })
}

fn validate_finalizers(finalizers: &[String]) -> Result<(), StoreError> {
    let mut errors = ValidationErrors::new();
    if finalizers.len() > MAX_FINALIZERS {
        errors.push_error(FieldPath::new("finalizers"), Reason::new("too many"));
    }
    for (index, finalizer) in finalizers.iter().enumerate() {
        let field = FieldPath::owned(format!("finalizers[{index}]"));
        if finalizer.is_empty() {
            errors.push_error(field, Reason::new("empty"));
            continue;
        }
        if finalizers
            .iter()
            .take(index)
            .any(|prior| prior == finalizer)
        {
            errors.push_error(field, Reason::new("duplicate"));
        }
    }

    errors.finish().map_err(StoreError::Invalid)
}

fn snapshot(key: &ResourceKey, resource: &Resource) -> ResourceSnapshot {
    ResourceSnapshot {
        key: key.clone(),
        resource: resource.clone(),
    }
}
