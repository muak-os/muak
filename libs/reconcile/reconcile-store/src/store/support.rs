//! Shared store lookup, watcher publishing, and pruning helpers.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use std::sync::Mutex;

use reconcile_core::definition::Definition;
use reconcile_core::meta::{Meta, ResourceKey};
use reconcile_core::name::Name;

use super::Store;
use crate::events::{WatchEvent, WatcherQueue};
use crate::failure::StoreError;
use crate::rings::{KindHistory, KindId};
use crate::types::Precondition;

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

fn unknown_kind(store: &Store, api_version: &str, kind: &str) -> StoreError {
    let has_version = store
        .registry
        .definitions()
        .iter()
        .any(|definition| definition.api_version == api_version);
    if has_version {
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
