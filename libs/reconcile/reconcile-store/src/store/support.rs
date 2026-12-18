//! Shared store lookup, watcher publishing, and pruning helpers.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use std::sync::Mutex;

use reconcile_core::definition::Definition;
use reconcile_core::failure::{NameError, ValidationError, ValidationErrors};
use reconcile_core::meta::{Meta, ResourceKey};
use reconcile_core::name::Name;
use reconcile_core::text::{FieldPath, Reason};
use serde_json::Value;

use super::Store;
use crate::events::{WatchEvent, WatcherQueue};
use crate::failure::StoreError;
use crate::rings::{KindHistory, KindId};
use crate::types::{ApplyError, Precondition, ValidatedDocument};

#[derive(Clone, Copy)]
pub(super) struct Candidate<'a> {
    pub(super) api_version: &'a str,
    pub(super) kind: &'a str,
    pub(super) name: &'a str,
    pub(super) spec: &'a Value,
    pub(super) prevalidated: Option<&'a Name>,
}

pub(super) fn validate_one(
    store: &Store,
    seen: &mut BTreeSet<ResourceKey>,
    candidate: Candidate<'_>,
) -> Result<ValidatedDocument, ApplyError> {
    let definition = resolve(store, candidate.api_version, candidate.kind)?;
    let name = match candidate.prevalidated {
        Some(name) => name.clone(),
        None => Name::new(candidate.name)
            .map_err(|error| base_name_error(definition, candidate.name, error))?,
    };
    let key = key_for(definition, &name);
    if !seen.insert(key.clone()) {
        return Err(ApplyError::Duplicate(key));
    }
    let identity = format!("{} {}", definition.kind, key.name);
    definition
        .validate_name(key.name.as_str())
        .map_err(|errors| ApplyError::Invalid {
            document: Some(identity.clone()),
            errors,
        })?;
    let spec = definition
        .validate_spec(candidate.spec)
        .map_err(|errors| ApplyError::Invalid {
            document: Some(identity),
            errors,
        })?;

    Ok(ValidatedDocument {
        key,
        spec,
        has_status: definition.has_status(),
    })
}

pub(super) fn definition_for_collection<'a>(
    store: &'a Store,
    api_version: &str,
    collection: &str,
) -> Result<&'a Definition, StoreError> {
    if let Some(definition) = store.registry.by_collection(api_version, collection) {
        return Ok(definition);
    }

    Err(unknown_kind(store, api_version, collection))
}

pub(super) fn definition_for_kind<'a>(
    store: &'a Store,
    api_version: &str,
    kind: &str,
) -> Result<&'a Definition, StoreError> {
    if let Some(definition) = store.registry.by_api_kind(api_version, kind) {
        return Ok(definition);
    }

    Err(unknown_kind(store, api_version, kind))
}

pub(super) fn key_for(definition: &Definition, name: &Name) -> ResourceKey {
    ResourceKey::new(
        definition.api_version.as_str(),
        definition.kind.as_str(),
        name.clone(),
    )
}

pub(super) fn check_precondition(
    precondition: Precondition,
    meta: &Meta,
) -> Result<(), StoreError> {
    let uid_mismatch = precondition.uid.is_some_and(|uid| uid != meta.uid);
    let version_mismatch = precondition
        .resource_version
        .is_some_and(|version| version != meta.resource_version);
    if uid_mismatch || version_mismatch {
        return Err(StoreError::Conflict {
            uid: meta.uid,
            resource_version: meta.resource_version,
        });
    }

    Ok(())
}

pub(super) const fn take_watcher_id(store: &mut Store) -> u64 {
    let id = store.next_watcher_id;
    store.next_watcher_id = store.next_watcher_id.saturating_add(1);

    id
}

pub(super) fn publish(store: &mut Store, kind: &KindId, event: &WatchEvent) {
    if event.resource_version().is_some() {
        let floor = store.history_floor;
        let history = store
            .history
            .entry(kind.clone())
            .or_insert_with(|| KindHistory::new(floor));
        history.push(event.clone());
    }
    if let Some(watchers) = store.watchers.get(kind) {
        push_watchers(watchers, event);
    }
}

pub(super) fn prune_watchers(store: &mut Store) {
    for watchers in store.watchers.values_mut() {
        watchers.retain(|_, queue| live_queue(queue));
    }
    store.watchers.retain(|_, watchers| !watchers.is_empty());
}

fn version_known(store: &Store, api_version: &str) -> bool {
    store
        .registry
        .definitions()
        .iter()
        .any(|definition| definition.api_version == api_version)
}

fn resolve<'a>(
    store: &'a Store,
    api_version: &str,
    kind: &str,
) -> Result<&'a Definition, ApplyError> {
    if let Some(definition) = store.registry.by_api_kind(api_version, kind) {
        return Ok(definition);
    }
    if version_known(store, api_version) {
        return Err(ApplyError::UnknownKind {
            api_version: api_version.into(),
            kind: kind.into(),
        });
    }

    Err(ApplyError::UnknownApiVersion {
        api_version: api_version.into(),
    })
}

fn base_name_error(definition: &Definition, raw_name: &str, error: NameError) -> ApplyError {
    ApplyError::Invalid {
        document: Some(format!("{} {raw_name}", definition.kind)),
        errors: ValidationErrors::from(ValidationError::new(
            FieldPath::new("name"),
            Reason::owned(error.to_string()),
        )),
    }
}

fn unknown_kind(store: &Store, api_version: &str, kind: &str) -> StoreError {
    if version_known(store, api_version) {
        return StoreError::UnknownKind {
            api_version: api_version.into(),
            kind: kind.into(),
        };
    }

    StoreError::UnknownApiVersion {
        api_version: api_version.into(),
    }
}

fn live_queue(queue: &mut Arc<Mutex<WatcherQueue>>) -> bool {
    queue.lock().is_ok_and(|queue| !queue.is_dropped())
}

fn push_watchers(watchers: &BTreeMap<u64, Arc<Mutex<WatcherQueue>>>, event: &WatchEvent) {
    for queue in watchers.values() {
        if let Ok(mut queue) = queue.lock() {
            queue.push(event.clone());
        }
    }
}
