//! Transactional pending change sets, snapshot building, and commit.

use alloc::collections::{BTreeMap, BTreeSet};

use reconcile_core::meta::{Resource, ResourceKey, ResourceVersion, Uid};
use serde_json::Value;

use super::{Store, support};
use crate::events::WatchEvent;
use crate::failure::{PersistError, StoreError};
use crate::rings::KindId;
use crate::snapshot;

/// Planned in-memory changes and events held back until persistence succeeds.
pub(super) struct Pending {
    resource_version: ResourceVersion,
    next_uid: Uid,
    upserts: BTreeMap<ResourceKey, Resource>,
    removals: BTreeSet<ResourceKey>,
    events: Vec<(KindId, WatchEvent)>,
}

impl Pending {
    /// Starts a pending change set at the current store counters.
    pub(super) const fn new(resource_version: ResourceVersion, next_uid: Uid) -> Self {
        Self {
            resource_version,
            next_uid,
            upserts: BTreeMap::new(),
            removals: BTreeSet::new(),
            events: Vec::new(),
        }
    }

    /// Advances and returns the next global resource version.
    pub(super) const fn bump_version(&mut self) -> ResourceVersion {
        self.resource_version = self.resource_version.next();

        self.resource_version
    }

    /// Allocates and returns the next resource uid.
    pub(super) const fn allocate_uid(&mut self) -> Uid {
        let uid = self.next_uid;
        self.next_uid = Uid::new(uid.get().saturating_add(1));

        uid
    }

    /// Returns whether any state change is pending.
    pub(super) fn has_changes(&self) -> bool {
        !self.upserts.is_empty() || !self.removals.is_empty()
    }

    /// Queues a resource creation or replacement and its event.
    pub(super) fn upsert(&mut self, key: ResourceKey, resource: Resource, event: WatchEvent) {
        let kind = KindId::new(&key.api_version, &key.kind);
        self.events.push((kind, event));
        self.upserts.insert(key, resource);
    }

    /// Queues a resource removal and its event.
    pub(super) fn remove(&mut self, key: ResourceKey, event: WatchEvent) {
        let kind = KindId::new(&key.api_version, &key.kind);
        self.events.push((kind, event));
        self.removals.insert(key);
    }
}

pub(super) fn current(store: &Store) -> Value {
    snapshot::current(
        &store.resources,
        &store.unregistered,
        store.resource_version,
        store.next_uid,
    )
}

pub(super) fn run<F>(store: &mut Store, pending: Pending, persist: &mut F) -> Result<(), StoreError>
where
    F: FnMut(&Value) -> Result<(), PersistError> + ?Sized,
{
    let snapshot = planned(store, &pending);
    persist(&snapshot).map_err(StoreError::Persistence)?;
    let resource_version = pending.resource_version;
    let next_uid = pending.next_uid;
    let Pending {
        upserts,
        removals,
        events,
        ..
    } = pending;
    for (key, resource) in upserts {
        store.resources.insert(key, resource);
    }
    for key in removals {
        store.resources.remove(&key);
    }
    store.resource_version = resource_version;
    store.next_uid = next_uid;
    for (kind, event) in events {
        support::publish(store, &kind, &event);
    }

    Ok(())
}

fn planned(store: &Store, pending: &Pending) -> Value {
    snapshot::planned(
        &store.resources,
        &store.unregistered,
        &pending.upserts,
        &pending.removals,
        pending.resource_version,
        pending.next_uid,
    )
}
