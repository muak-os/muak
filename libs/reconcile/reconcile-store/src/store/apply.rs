//! Apply batch validation, defaulting, and atomic creation or update.

use alloc::collections::BTreeSet;

use reconcile_core::meta::{Meta, Resource, ResourceDocument, ResourceKey, Timestamp};
use serde_json::{Map, Value};

use super::Store;
use super::commit::{self, Pending};
use super::support::{self, Candidate};
use crate::events::WatchEvent;
use crate::failure::{PersistError, StoreError};
use crate::types::{ApplyError, ApplyInput, ApplyResult, ResourceSnapshot, ValidatedDocument};

pub(super) fn run<F>(
    store: &mut Store,
    documents: &[ResourceDocument],
    now: Timestamp,
    persist: &mut F,
) -> Result<ApplyResult, StoreError>
where
    F: FnMut(&Value) -> Result<(), PersistError> + ?Sized,
{
    let validated_documents = validate_documents(store, documents).map_err(store_error)?;

    validated(store, validated_documents, now, persist)
}

pub(super) fn validate_inputs<'a, 'b>(
    store: &Store,
    documents: &'a [ApplyInput<'b>],
) -> Result<Vec<ValidatedDocument>, ApplyError>
where
    'b: 'a,
{
    validate_batch(
        store,
        documents.len(),
        documents.iter().map(|document| Candidate {
            api_version: document.api_version,
            kind: document.kind,
            name: document.name,
            spec: document.spec,
            prevalidated: None,
        }),
    )
}

pub(super) fn validate_documents(
    store: &Store,
    documents: &[ResourceDocument],
) -> Result<Vec<ValidatedDocument>, ApplyError> {
    validate_batch(
        store,
        documents.len(),
        documents.iter().map(|document| Candidate {
            api_version: document.api_version.as_str(),
            kind: document.kind.as_str(),
            name: document.name.as_str(),
            spec: &document.spec,
            prevalidated: Some(&document.name),
        }),
    )
}

pub(super) fn validated<F>(
    store: &mut Store,
    validated: Vec<ValidatedDocument>,
    now: Timestamp,
    persist: &mut F,
) -> Result<ApplyResult, StoreError>
where
    F: FnMut(&Value) -> Result<(), PersistError> + ?Sized,
{
    let mut created = Vec::new();
    let mut updated = Vec::new();
    let mut pending = Pending::new(store.resource_version, store.next_uid);
    for document in validated {
        plan_document(
            store,
            &mut pending,
            &mut created,
            &mut updated,
            document,
            now,
        )?;
    }
    if pending.has_changes() {
        commit::run(store, pending, persist)?;
    }

    Ok(ApplyResult {
        created,
        updated,
        resource_version: store.resource_version,
    })
}

fn validate_batch<'a, I>(
    store: &Store,
    capacity: usize,
    candidates: I,
) -> Result<Vec<ValidatedDocument>, ApplyError>
where
    I: Iterator<Item = Candidate<'a>>,
{
    let mut seen = BTreeSet::new();
    let mut validated = Vec::with_capacity(capacity);
    for candidate in candidates {
        validated.push(support::validate_one(store, &mut seen, candidate)?);
    }

    Ok(validated)
}

fn store_error(error: ApplyError) -> StoreError {
    match error {
        ApplyError::UnknownApiVersion { api_version } => {
            StoreError::UnknownApiVersion { api_version }
        }
        ApplyError::UnknownKind { api_version, kind } => {
            StoreError::UnknownKind { api_version, kind }
        }
        ApplyError::Duplicate(key) => StoreError::Duplicate(key),
        ApplyError::Invalid { errors, .. } => StoreError::Invalid(errors),
    }
}

fn plan_document(
    store: &Store,
    pending: &mut Pending,
    created: &mut Vec<ResourceKey>,
    updated: &mut Vec<ResourceKey>,
    document: ValidatedDocument,
    now: Timestamp,
) -> Result<(), StoreError> {
    let Some(existing) = store.resources.get(&document.key) else {
        plan_create(pending, created, document, now);
        return Ok(());
    };
    if existing.meta.deletion_timestamp.is_some() && existing.spec != document.spec {
        return Err(StoreError::Conflict {
            uid: existing.meta.uid,
            resource_version: existing.meta.resource_version,
        });
    }
    updated.push(document.key.clone());
    if existing.spec == document.spec {
        return Ok(());
    }
    plan_modify(pending, existing, document, now);

    Ok(())
}

fn plan_create(
    pending: &mut Pending,
    created: &mut Vec<ResourceKey>,
    document: ValidatedDocument,
    now: Timestamp,
) {
    let uid = pending.allocate_uid();
    let resource_version = pending.bump_version();
    let mut meta = Meta::new(uid, now);
    meta.resource_version = resource_version;
    let status = document.has_status.then(|| Value::Object(Map::new()));
    let resource = Resource::new(meta, document.spec, status);
    let event = WatchEvent::Added(ResourceSnapshot {
        key: document.key.clone(),
        resource: resource.clone(),
    });
    created.push(document.key.clone());
    pending.upsert(document.key, resource, event);
}

fn plan_modify(
    pending: &mut Pending,
    existing: &Resource,
    document: ValidatedDocument,
    now: Timestamp,
) {
    let mut resource = existing.clone();
    let resource_version = pending.bump_version();
    resource.meta.generation = resource.meta.generation.next();
    resource.meta.resource_version = resource_version;
    resource.meta.updated_at = now;
    resource.spec = document.spec;
    let event = WatchEvent::Modified(ResourceSnapshot {
        key: document.key.clone(),
        resource: resource.clone(),
    });
    pending.upsert(document.key, resource, event);
}
