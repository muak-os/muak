#![cfg(test)]

use reconcile_core::definition::Definition;
use reconcile_core::meta::{Generation, Meta, ResourceDocument, ResourceVersion, Timestamp, Uid};
use reconcile_core::name::Name;
use reconcile_core::registry::Registry;
use reconcile_store::events::{WatchEvent, WatchFeed};
use reconcile_store::failure::{PersistError, StoreError};
use reconcile_store::store::Store;
use reconcile_store::types::{
    ApplyResult, DeleteResult, FinalizerResult, Precondition, ResourceTarget,
};
use serde_json::{Value, json};

pub(super) const LINK_API: &str = "network.muak.dev/v1alpha1";
pub(super) const LINK_KIND: &str = "Link";
pub(super) const PLAIN_API: &str = "example.muak.dev/v1";
pub(super) const PLAIN_KIND: &str = "Plain";

pub(super) fn invalid_pairs(error: StoreError) -> Vec<(String, String)> {
    let StoreError::Invalid(errors) = error else {
        panic!("expected invalid error, got {error:?}");
    };
    let mut pairs = Vec::new();
    for item in errors.iter() {
        pairs.push((
            String::from(item.field.as_str()),
            String::from(item.reason.as_str()),
        ));
    }

    pairs
}

fn link_entry() -> Value {
    json!({
        "api_version": LINK_API,
        "kind": LINK_KIND,
        "plural": "links",
        "singular": "link",
        "short_names": ["ln"],
        "status": true,
        "conditions": true,
        "cardinality": "many",
        "name_schema": {
            "type": "string",
            "minLength": 1_u64,
            "maxLength": 15_u64,
            "forbiddenCharacters": "/:",
            "forbidWhitespace": true,
            "not": {"enum": [".", ".."]}
        },
        "spec_schema": {
            "type": "object",
            "additionalProperties": false,
            "required": ["type"],
            "properties": {
                "type": {"type": "string", "enum": ["dummy"]},
                "up": {"type": "boolean", "default": false},
                "mtu": {"type": "integer", "minimum": 576_i64, "maximum": 0xFFFF_i64}
            }
        },
        "status_schema": {
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "ready": {"type": "boolean"},
                "exists": {"type": "boolean"},
                "admin": {"type": "boolean"},
                "mtu": {"type": "integer"}
            }
        },
        "print_columns": [
            {"name": "Ready", "path": "status.ready"},
            {"name": "Admin", "path": "status.admin"}
        ]
    })
}

fn plain_entry() -> Value {
    json!({
        "api_version": PLAIN_API,
        "kind": PLAIN_KIND,
        "plural": "plains",
        "singular": "plain",
        "short_names": ["pl"],
        "spec_schema": {
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "value": {"type": "string", "default": "unset"}
            }
        }
    })
}

fn parse_definitions(entries: Vec<Value>) -> Vec<Definition> {
    let mut document = json!({
        "api_version": "muak.dev/v1"
    });
    document["definition"] = Value::Array(entries);

    Definition::parse_document(&document).unwrap()
}

pub(super) fn registry() -> Registry {
    let definitions = parse_definitions(vec![link_entry(), plain_entry()]);

    Registry::from_definitions(definitions).unwrap()
}

pub(super) fn link_only_registry() -> Registry {
    let definitions = parse_definitions(vec![link_entry()]);

    Registry::from_definitions(definitions).unwrap()
}

pub(super) fn new_store() -> Store {
    Store::new(registry())
}

pub(super) fn name(value: &str) -> Name {
    Name::new(value).unwrap()
}

pub(super) fn link_spec() -> Value {
    json!({"type": "dummy"})
}

pub(super) fn link_spec_up(up: bool) -> Value {
    json!({"type": "dummy", "up": up})
}

pub(super) fn link_spec_mtu(mtu: i64) -> Value {
    json!({"type": "dummy", "mtu": mtu})
}

pub(super) fn plain_spec() -> Value {
    Value::Object(serde_json::Map::new())
}

pub(super) fn document(
    api_version: &str,
    kind: &str,
    resource_name: &str,
    spec: Value,
) -> ResourceDocument {
    ResourceDocument {
        api_version: String::from(api_version),
        kind: String::from(kind),
        name: name(resource_name),
        spec,
    }
}

pub(super) fn link_doc(resource_name: &str) -> ResourceDocument {
    document(LINK_API, LINK_KIND, resource_name, link_spec())
}

pub(super) fn link_doc_spec(resource_name: &str, spec: Value) -> ResourceDocument {
    document(LINK_API, LINK_KIND, resource_name, spec)
}

pub(super) fn plain_doc(resource_name: &str) -> ResourceDocument {
    document(PLAIN_API, PLAIN_KIND, resource_name, plain_spec())
}

pub(super) const fn link_target(resource_name: &Name) -> ResourceTarget<'_> {
    ResourceTarget::new(LINK_API, LINK_KIND, resource_name)
}

pub(super) const fn plain_target(resource_name: &Name) -> ResourceTarget<'_> {
    ResourceTarget::new(PLAIN_API, PLAIN_KIND, resource_name)
}

pub(super) fn precondition(uid: Option<u64>, resource_version: Option<u64>) -> Precondition {
    Precondition::new(
        uid.map(Uid::new),
        resource_version.map(ResourceVersion::new),
    )
}

pub(super) fn noop(snapshot: &Value) -> Result<(), PersistError> {
    if snapshot["resource_version"].as_u64() == Some(u64::MAX) {
        return Err(PersistError::new("version overflow"));
    }

    Ok(())
}

pub(super) fn apply_now(
    store: &mut Store,
    documents: &[ResourceDocument],
    now: u64,
) -> Result<ApplyResult, StoreError> {
    let mut persist = noop;

    store.apply(documents, Timestamp::new(now), &mut persist)
}

pub(super) fn status_now(
    store: &mut Store,
    target: ResourceTarget<'_>,
    precondition: Precondition,
    observed_generation: u64,
    status: &Value,
    now: u64,
) -> Result<ResourceVersion, StoreError> {
    let mut persist = noop;

    store.update_status(
        target,
        precondition,
        Generation::new(observed_generation),
        status,
        Timestamp::new(now),
        &mut persist,
    )
}

pub(super) fn finalizers_now(
    store: &mut Store,
    target: ResourceTarget<'_>,
    precondition: Precondition,
    finalizers: Vec<String>,
    now: u64,
) -> Result<FinalizerResult, StoreError> {
    let mut persist = noop;

    store.update_finalizers(
        target,
        precondition,
        finalizers,
        Timestamp::new(now),
        &mut persist,
    )
}

pub(super) fn delete_now(
    store: &mut Store,
    target: ResourceTarget<'_>,
    precondition: Precondition,
    now: u64,
) -> Result<DeleteResult, StoreError> {
    let mut persist = noop;

    store.delete(target, precondition, Timestamp::new(now), &mut persist)
}

pub(super) fn status_ready(ready: bool) -> Value {
    json!({"ready": ready})
}

pub(super) fn condition(condition_type: &str, status: &str) -> Value {
    json!({
        "type": condition_type,
        "status": status,
        "reason": "Reason",
        "message": "message",
        "observed_generation": 1_u64,
        "last_transition_time": 100_u64
    })
}

pub(super) fn status_conditions(conditions: &[Value]) -> Value {
    let mut status = json!({});
    status["conditions"] = Value::Array(conditions.to_vec());

    status
}

pub(super) const fn meta(uid: u64, resource_version: u64) -> Meta {
    let mut meta = Meta::new(Uid::new(uid), Timestamp::new(100));
    meta.resource_version = ResourceVersion::new(resource_version);

    meta
}

pub(super) fn entry_value(
    api_version: &str,
    kind: &str,
    resource_name: &str,
    meta: &Meta,
    spec: Value,
    status: Option<Value>,
) -> Value {
    let mut entry = json!({
        "api_version": api_version,
        "kind": kind,
        "name": resource_name,
        "uid": meta.uid.get(),
        "generation": meta.generation.get(),
        "resource_version": meta.resource_version.get(),
        "observed_generation": meta.observed_generation.get(),
        "finalizers": meta.finalizers,
        "created_at": meta.created_at.get(),
        "updated_at": meta.updated_at.get()
    });
    entry["spec"] = spec;
    if let Some(timestamp) = meta.deletion_timestamp {
        entry["deletion_timestamp"] = json!(timestamp.get());
    }
    if let Some(status) = status {
        entry["status"] = status;
    }

    entry
}

pub(super) fn link_entry_json(resource_name: &str, spec: Value, status: Option<Value>) -> Value {
    entry_value(
        LINK_API,
        LINK_KIND,
        resource_name,
        &meta(1, 1),
        spec,
        status,
    )
}

pub(super) fn plain_entry_json(resource_name: &str, status: Option<Value>) -> Value {
    entry_value(
        PLAIN_API,
        PLAIN_KIND,
        resource_name,
        &meta(2, 1),
        plain_spec(),
        status,
    )
}

pub(super) fn snapshot_value(resource_version: u64, next_uid: u64, resources: Vec<Value>) -> Value {
    let mut snapshot = json!({
        "api_version": "muak.dev/v1",
        "resource_version": resource_version,
        "next_uid": next_uid
    });
    snapshot["resource"] = Value::Array(resources);

    snapshot
}

pub(super) fn raw_entry(api_version: &str, kind: &str, resource_name: &str, uid: u64) -> Value {
    json!({
        "api_version": api_version,
        "kind": kind,
        "name": resource_name,
        "uid": uid,
        "generation": 1_u64,
        "resource_version": 1_u64,
        "observed_generation": 0_u64,
        "finalizers": [],
        "created_at": 100_u64,
        "updated_at": 100_u64,
        "spec": {}
    })
}

pub(super) fn ghost_raw_entry() -> Value {
    raw_entry("ghost.muak.dev/v1", "Ghost", "ghost0", 9)
}

pub(super) fn plain_raw_entry(resource_name: &str) -> Value {
    raw_entry(PLAIN_API, PLAIN_KIND, resource_name, 10)
}

pub(super) fn drain_feed(feed: &mut WatchFeed) -> Vec<WatchEvent> {
    let mut events = Vec::new();
    while let Some(event) = feed.poll_event() {
        events.push(event);
    }

    events
}
