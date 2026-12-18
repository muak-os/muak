//! Local resource cache and snapshot reconciliation.

use alloc::collections::BTreeMap;

use crate::wire::identity::ResourceKey;
use crate::wire::object::Resource;

/// One cache change discovered while reconciling a list snapshot.
#[derive(Clone, Debug, PartialEq)]
pub enum CacheChange {
    /// A resource is newly present in the snapshot.
    Added {
        /// Resource identity.
        key: ResourceKey,
        /// Current resource object.
        resource: Resource,
    },
    /// A resource changed compared to the cached object.
    Modified {
        /// Resource identity.
        key: ResourceKey,
        /// Current resource object.
        resource: Resource,
    },
    /// A cached resource is absent from the snapshot.
    Deleted {
        /// Resource identity.
        key: ResourceKey,
        /// Last cached resource object.
        resource: Resource,
    },
}

/// Local cache of current resources keyed by full resource identity.
#[derive(Clone, Debug, Default)]
pub struct Cache {
    resources: BTreeMap<ResourceKey, Resource>,
    resource_version: Option<u64>,
}

impl Cache {
    /// Creates an empty cache.
    #[must_use = "creates a cache value"]
    pub const fn new() -> Self {
        Self {
            resources: BTreeMap::new(),
            resource_version: None,
        }
    }

    /// Inserts or replaces a resource, returning the previous value.
    pub fn insert(&mut self, key: ResourceKey, resource: Resource) -> Option<Resource> {
        self.resources.insert(key, resource)
    }

    /// Removes a resource, returning it when present.
    pub fn remove(&mut self, key: &ResourceKey) -> Option<Resource> {
        self.resources.remove(key)
    }

    /// Returns a cached resource.
    #[must_use = "returns the cached resource"]
    pub fn get(&self, key: &ResourceKey) -> Option<&Resource> {
        self.resources.get(key)
    }

    /// Iterates over cached key and resource pairs in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&ResourceKey, &Resource)> {
        self.resources.iter()
    }

    /// Returns the number of cached resources.
    #[must_use = "returns the cache length"]
    pub fn len(&self) -> usize {
        self.resources.len()
    }

    /// Returns whether the cache holds no resources.
    #[must_use = "checks cache emptiness"]
    pub fn is_empty(&self) -> bool {
        self.resources.is_empty()
    }

    /// Returns the last observed or list snapshot resource version.
    #[must_use = "returns the cached resource version"]
    pub const fn resource_version(&self) -> Option<u64> {
        self.resource_version
    }

    /// Records the resource version associated with the latest bookmark or snapshot.
    pub const fn set_resource_version(&mut self, resource_version: u64) {
        self.resource_version = Some(resource_version);
    }

    /// Replaces the cache contents with a snapshot and returns deterministic diff changes.
    pub fn reconcile(
        &mut self,
        snapshot: BTreeMap<ResourceKey, Resource>,
        resource_version: u64,
    ) -> Vec<CacheChange> {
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
    changes: &mut Vec<CacheChange>,
) {
    for (key, resource) in previous {
        if snapshot.contains_key(key) {
            continue;
        }
        changes.push(CacheChange::Deleted {
            key: key.clone(),
            resource: resource.clone(),
        });
    }
}

fn collect_upserts(
    previous: &BTreeMap<ResourceKey, Resource>,
    snapshot: &BTreeMap<ResourceKey, Resource>,
    changes: &mut Vec<CacheChange>,
) {
    for (key, resource) in snapshot {
        match previous.get(key) {
            None => changes.push(CacheChange::Added {
                key: key.clone(),
                resource: resource.clone(),
            }),
            Some(cached) if cached != resource => changes.push(CacheChange::Modified {
                key: key.clone(),
                resource: resource.clone(),
            }),
            Some(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::collections::BTreeMap;

    use serde_json::json;

    use super::{Cache, CacheChange};
    use crate::wire::identity::ResourceKey;
    use crate::wire::object::Resource;

    fn resource(name: &str, resource_version: u64) -> Resource {
        Resource::parse(json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "name": name,
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": resource_version,
            "observed_generation": 0_u64,
            "finalizers": [],
            "spec": {}
        }))
        .unwrap()
    }

    fn key(name: &str) -> ResourceKey {
        ResourceKey {
            api_version: "example.test/v1".to_owned(),
            kind: "Widget".to_owned(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn insert_get_remove_and_version() {
        // ARRANGE
        let mut cache = Cache::new();
        let item_key = key("a");

        // ACT
        let previous = cache.insert(item_key.clone(), resource("a", 1));
        cache.set_resource_version(4);
        let stored_version = cache.get(&item_key).unwrap().resource_version();
        let removed = cache.remove(&item_key);

        // ASSERT
        assert!(previous.is_none());
        assert_eq!(stored_version, 1);
        assert_eq!(cache.resource_version(), Some(4));
        assert!(removed.is_some());
        assert!(cache.is_empty());
    }

    #[test]
    fn reconcile_emits_added_modified_deleted_then_bookmark_state() {
        // ARRANGE
        let mut cache = Cache::new();
        cache.insert(key("keep"), resource("keep", 1));
        cache.insert(key("gone"), resource("gone", 1));
        cache.insert(key("change"), resource("change", 1));
        let mut snapshot = BTreeMap::new();
        snapshot.insert(key("keep"), resource("keep", 1));
        snapshot.insert(key("change"), resource("change", 2));
        snapshot.insert(key("new"), resource("new", 2));

        // ACT
        let changes = cache.reconcile(snapshot, 2);

        // ASSERT
        assert_eq!(changes.len(), 3);
        assert!(matches!(&changes[0], CacheChange::Deleted { key, .. } if key.name == "gone"));
        assert!(matches!(&changes[1], CacheChange::Modified { key, .. } if key.name == "change"));
        assert!(matches!(&changes[2], CacheChange::Added { key, .. } if key.name == "new"));
        assert_eq!(cache.resource_version(), Some(2));
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.iter().count(), 3);
        assert_eq!(cache.get(&key("change")).unwrap().resource_version(), 2);
    }
}
