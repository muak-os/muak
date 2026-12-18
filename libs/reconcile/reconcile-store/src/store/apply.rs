//! Apply batch validation, defaulting, and atomic creation or update.

use alloc::collections::BTreeSet;

use reconcile_core::meta::{Meta, Resource, ResourceDocument, ResourceKey, Timestamp};
use serde_json::{Map, Value};

use super::commit::{self, Pending};
use super::{Store, support};
use crate::events::WatchEvent;
use crate::failure::{PersistError, StoreError};
use crate::types::{ApplyResult, ResourceSnapshot};

struct ValidatedDocument {
    key: ResourceKey,
    spec: Value,
    has_status: bool,
}

pub(super) fn run<F>(
    store: &mut Store,
    documents: &[ResourceDocument],
    now: Timestamp,
    persist: &mut F,
) -> Result<ApplyResult, StoreError>
where
    F: FnMut(&Value) -> Result<(), PersistError> + ?Sized,
{
    let validated = validate_documents(store, documents)?;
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
        deleted: Vec::new(),
        resource_version: store.resource_version,
    })
}

fn validate_documents(
    store: &Store,
    documents: &[ResourceDocument],
) -> Result<Vec<ValidatedDocument>, StoreError> {
    let mut seen = BTreeSet::new();
    let mut validated = Vec::with_capacity(documents.len());
    for document in documents {
        validate_document(store, &mut seen, &mut validated, document)?;
    }

    Ok(validated)
}

fn validate_document(
    store: &Store,
    seen: &mut BTreeSet<ResourceKey>,
    validated: &mut Vec<ValidatedDocument>,
    document: &ResourceDocument,
) -> Result<(), StoreError> {
    let key = ResourceKey::new(
        document.api_version.as_str(),
        document.kind.as_str(),
        document.name.clone(),
    );
    if !seen.insert(key.clone()) {
        return Err(StoreError::Duplicate(key));
    }
    let definition = support::definition_for_kind(store, &document.api_version, &document.kind)?;
    definition
        .validate_name(document.name.as_str())
        .map_err(StoreError::Invalid)?;
    let spec = definition
        .validate_spec(&document.spec)
        .map_err(StoreError::Invalid)?;
    validated.push(ValidatedDocument {
        key,
        spec,
        has_status: definition.has_status(),
    });

    Ok(())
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
