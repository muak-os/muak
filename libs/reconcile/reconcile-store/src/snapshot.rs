//! Canonical JSON serialization for persisted store snapshots.

use alloc::collections::{BTreeMap, BTreeSet};

use reconcile_core::SNAPSHOT_API_VERSION;
use reconcile_core::meta::{Resource, ResourceKey, ResourceVersion, Uid};
use serde_json::{Map, Value};

/// Builds a canonical snapshot document for the current store state.
pub(crate) fn current(
    resources: &BTreeMap<ResourceKey, Resource>,
    unregistered: &BTreeMap<ResourceKey, Value>,
    resource_version: ResourceVersion,
    next_uid: Uid,
) -> Value {
    let mut entries = Vec::with_capacity(resources.len().saturating_add(unregistered.len()));
    for (key, resource) in resources {
        entries.push((key.clone(), entry(key, resource)));
    }
    push_unregistered(&mut entries, unregistered);

    document(resource_version, next_uid, entries)
}

/// Builds a canonical snapshot document with pending upserts and removals applied.
pub(crate) fn planned(
    resources: &BTreeMap<ResourceKey, Resource>,
    unregistered: &BTreeMap<ResourceKey, Value>,
    upserts: &BTreeMap<ResourceKey, Resource>,
    removals: &BTreeSet<ResourceKey>,
    resource_version: ResourceVersion,
    next_uid: Uid,
) -> Value {
    let capacity = resources
        .len()
        .saturating_add(unregistered.len())
        .saturating_add(upserts.len());
    let mut entries = Vec::with_capacity(capacity);
    for (key, resource) in resources {
        if removals.contains(key) {
            continue;
        }
        let resource = upserts.get(key).map_or(resource, |next| next);
        entries.push((key.clone(), entry(key, resource)));
    }
    for (key, resource) in upserts {
        if !resources.contains_key(key) {
            entries.push((key.clone(), entry(key, resource)));
        }
    }
    push_unregistered(&mut entries, unregistered);

    document(resource_version, next_uid, entries)
}

fn push_unregistered(
    entries: &mut Vec<(ResourceKey, Value)>,
    unregistered: &BTreeMap<ResourceKey, Value>,
) {
    for (key, raw) in unregistered {
        entries.push((key.clone(), raw.clone()));
    }
}

fn document(
    resource_version: ResourceVersion,
    next_uid: Uid,
    mut entries: Vec<(ResourceKey, Value)>,
) -> Value {
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let resources: Vec<Value> = entries.into_iter().map(|(_, value)| value).collect();
    let mut map = Map::new();
    map.insert(
        String::from("api_version"),
        Value::String(String::from(SNAPSHOT_API_VERSION)),
    );
    map.insert(
        String::from("resource_version"),
        Value::from(resource_version.get()),
    );
    map.insert(String::from("next_uid"), Value::from(next_uid.get()));
    map.insert(String::from("resource"), Value::Array(resources));

    Value::Object(map)
}

fn entry(key: &ResourceKey, resource: &Resource) -> Value {
    Value::Object(reconcile_core::object::resource(key, resource))
}
