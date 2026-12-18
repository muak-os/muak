//! Canonical JSON serialization for persisted store snapshots.

use alloc::collections::{BTreeMap, BTreeSet};

use reconcile_core::meta::{Resource, ResourceKey, ResourceVersion, Uid};
use serde_json::{Map, Value};

use crate::SNAPSHOT_API_VERSION;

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
    let meta = &resource.meta;
    let mut map = Map::new();
    map.insert(
        String::from("api_version"),
        Value::String(key.api_version.clone()),
    );
    map.insert(String::from("kind"), Value::String(key.kind.clone()));
    map.insert(
        String::from("name"),
        Value::String(String::from(key.name.as_str())),
    );
    map.insert(String::from("uid"), Value::from(meta.uid.get()));
    map.insert(
        String::from("generation"),
        Value::from(meta.generation.get()),
    );
    map.insert(
        String::from("resource_version"),
        Value::from(meta.resource_version.get()),
    );
    map.insert(
        String::from("observed_generation"),
        Value::from(meta.observed_generation.get()),
    );
    if let Some(timestamp) = meta.deletion_timestamp {
        map.insert(
            String::from("deletion_timestamp"),
            Value::from(timestamp.get()),
        );
    }
    map.insert(
        String::from("finalizers"),
        Value::Array(
            meta.finalizers
                .iter()
                .map(|finalizer| Value::String(finalizer.clone()))
                .collect(),
        ),
    );
    map.insert(
        String::from("created_at"),
        Value::from(meta.created_at.get()),
    );
    map.insert(
        String::from("updated_at"),
        Value::from(meta.updated_at.get()),
    );
    map.insert(String::from("spec"), resource.spec.clone());
    if let Some(status) = resource.status.as_ref() {
        map.insert(String::from("status"), status.clone());
    }

    Value::Object(map)
}
