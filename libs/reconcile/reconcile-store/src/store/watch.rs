//! Watch subscription setup and live watcher bookkeeping.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use std::sync::Mutex;

use reconcile_core::meta::{Resource, ResourceKey, ResourceVersion};

use super::{Store, support};
use crate::events::{WatchEvent, WatchFeed, WatcherQueue};
use crate::failure::StoreError;
use crate::rings::KindId;
use crate::types::ResourceSnapshot;

pub(super) fn open(
    store: &mut Store,
    api_version: &str,
    collection: &str,
    from: ResourceVersion,
) -> Result<WatchFeed, StoreError> {
    let definition = support::definition_for_collection(store, api_version, collection)?;
    let kind = KindId::new(&definition.api_version, &definition.kind);
    let pending = replay_events(store, &kind, from)?;
    support::prune_watchers(store);
    let id = support::take_watcher_id(store);
    let queue = Arc::new(Mutex::new(WatcherQueue::new()));
    store
        .watchers
        .entry(kind)
        .or_default()
        .insert(id, Arc::clone(&queue));

    Ok(WatchFeed::new(pending, queue))
}

pub(super) fn count(store: &mut Store) -> usize {
    support::prune_watchers(store);

    store
        .watchers
        .values()
        .map(alloc::collections::BTreeMap::len)
        .sum()
}

fn replay_events(
    store: &Store,
    kind: &KindId,
    from: ResourceVersion,
) -> Result<VecDeque<WatchEvent>, StoreError> {
    let current = store.resource_version;
    if from > current {
        return Err(StoreError::Gone);
    }
    let mut pending = if from == ResourceVersion::new(0) {
        snapshot_events(store, kind)
    } else {
        history_events(store, kind, from)?
    };
    pending.push_back(WatchEvent::Bookmark(current));

    Ok(pending)
}

fn snapshot_events(store: &Store, kind: &KindId) -> VecDeque<WatchEvent> {
    let mut pending = VecDeque::new();
    for (key, resource) in &store.resources {
        if key.api_version == kind.api_version() && key.kind == kind.kind() {
            pending.push_back(added(key, resource));
        }
    }

    pending
}

fn history_events(
    store: &Store,
    kind: &KindId,
    from: ResourceVersion,
) -> Result<VecDeque<WatchEvent>, StoreError> {
    let floor = store.history.get(kind).map_or(
        store.history_floor,
        crate::rings::KindHistory::evicted_through,
    );
    if from < floor {
        return Err(StoreError::Gone);
    }
    let mut pending = VecDeque::new();
    if let Some(history) = store.history.get(kind) {
        pending.extend(history.replay_after(from));
    }

    Ok(pending)
}

fn added(key: &ResourceKey, resource: &Resource) -> WatchEvent {
    WatchEvent::Added(ResourceSnapshot {
        key: key.clone(),
        resource: resource.clone(),
    })
}
