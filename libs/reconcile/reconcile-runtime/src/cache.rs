//! Local resource cache and snapshot reconciliation.

use alloc::collections::BTreeMap;

use reconcile_client::wire::identity::ResourceKey;
use reconcile_client::wire::object::Resource;

use crate::feed::Event;

/// Local cache of current resources keyed by full resource identity.
pub(crate) struct Cache {
    resources: BTreeMap<ResourceKey, Resource>,
    resource_version: Option<u64>,
}

impl Cache {
    /// Creates an empty cache.
    #[must_use = "creates a cache value"]
    pub(crate) const fn new() -> Self {
        Self {
            resources: BTreeMap::new(),
            resource_version: None,
        }
    }

    /// Inserts or replaces a resource.
    pub(crate) fn insert(&mut self, key: ResourceKey, resource: Resource) {
        self.resources.insert(key, resource);
    }

    /// Removes a resource when present.
    pub(crate) fn remove(&mut self, key: &ResourceKey) {
        self.resources.remove(key);
    }

    /// Returns a cached resource.
    #[must_use = "returns the cached resource"]
    pub(crate) fn get(&self, key: &ResourceKey) -> Option<&Resource> {
        self.resources.get(key)
    }

    /// Returns the last observed or list snapshot resource version.
    #[must_use = "returns the cached resource version"]
    pub(crate) const fn resource_version(&self) -> Option<u64> {
        self.resource_version
    }

    /// Records the resource version associated with the latest bookmark or snapshot.
    pub(crate) const fn set_resource_version(&mut self, resource_version: u64) {
        self.resource_version = Some(resource_version);
    }

    /// Replaces the cache contents with a snapshot and returns deterministic change events.
    pub(crate) fn reconcile(
        &mut self,
        snapshot: BTreeMap<ResourceKey, Resource>,
        resource_version: u64,
    ) -> Vec<Event> {
        let previous = core::mem::take(&mut self.resources);
        let mut changes = Vec::new();
        collect_deleted(&previous, &snapshot, &mut changes);
        collect_upserts(&previous, &snapshot, &mut changes);
        self.resources = snapshot;
        self.resource_version = Some(resource_version);

        changes
    }
}

fn collect_deleted(
    previous: &BTreeMap<ResourceKey, Resource>,
    snapshot: &BTreeMap<ResourceKey, Resource>,
    changes: &mut Vec<Event>,
) {
    for (key, resource) in previous {
        if snapshot.contains_key(key) {
            continue;
        }
        changes.push(Event::Deleted {
            key: key.clone(),
            resource: resource.clone(),
        });
    }
}

fn collect_upserts(
    previous: &BTreeMap<ResourceKey, Resource>,
    snapshot: &BTreeMap<ResourceKey, Resource>,
    changes: &mut Vec<Event>,
) {
    for (key, resource) in snapshot {
        match previous.get(key) {
            None => changes.push(Event::Added {
                key: key.clone(),
                resource: resource.clone(),
            }),
            Some(cached) if cached != resource => changes.push(Event::Modified {
                key: key.clone(),
                resource: resource.clone(),
            }),
            Some(_) => {}
        }
    }
}
