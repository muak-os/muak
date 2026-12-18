//! Direct JSON wire shapes for catalog, resources, keys, results, and watch events.

use reconcile_core::definition::Definition;
use reconcile_core::meta::{Resource, ResourceKey, ResourceVersion};
use reconcile_core::registry::Registry;
use reconcile_store::events::WatchEvent;
use reconcile_store::types::{ApplyResult, FinalizerResult};
use serde_json::{Map, Value, json};

/// Builds the `GET /apis` catalog object listing every registered kind in registry order.
pub(crate) fn catalog(registry: &Registry) -> Value {
    let kinds = registry
        .definitions()
        .iter()
        .map(definition_json)
        .collect::<Vec<_>>();

    json!({ "kinds": kinds })
}

/// Builds one resource object, optionally with computed print columns.
pub(crate) fn resource(
    definition: &Definition,
    key: &ResourceKey,
    stored: &Resource,
    columns: bool,
) -> Value {
    let meta = &stored.meta;
    let finalizers = meta
        .finalizers
        .iter()
        .map(|finalizer| Value::String(finalizer.clone()))
        .collect();
    let deletion_timestamp = meta
        .deletion_timestamp
        .map_or(Value::Null, |timestamp| Value::from(timestamp.get()));
    let mut object = Map::new();
    object.insert(
        String::from("api_version"),
        Value::String(key.api_version.clone()),
    );
    object.insert(String::from("kind"), Value::String(key.kind.clone()));
    object.insert(
        String::from("name"),
        Value::String(String::from(key.name.as_str())),
    );
    object.insert(String::from("uid"), Value::from(meta.uid.get()));
    object.insert(
        String::from("generation"),
        Value::from(meta.generation.get()),
    );
    object.insert(
        String::from("resource_version"),
        Value::from(meta.resource_version.get()),
    );
    object.insert(
        String::from("observed_generation"),
        Value::from(meta.observed_generation.get()),
    );
    object.insert(String::from("deletion_timestamp"), deletion_timestamp);
    object.insert(String::from("finalizers"), Value::Array(finalizers));
    object.insert(
        String::from("created_at"),
        Value::from(meta.created_at.get()),
    );
    object.insert(
        String::from("updated_at"),
        Value::from(meta.updated_at.get()),
    );
    object.insert(String::from("spec"), stored.spec.clone());
    if definition.has_status() {
        let status = stored
            .status
            .clone()
            .unwrap_or_else(|| Value::Object(Map::new()));
        object.insert(String::from("status"), status);
    }
    let mut value = Value::Object(object);
    if columns {
        let computed = columns_value(definition, &value);
        if let Value::Object(ref mut map) = value {
            map.insert(String::from("columns"), computed);
        }
    }

    value
}

/// Builds the identity object of one resource key.
pub(crate) fn key_json(key: &ResourceKey) -> Value {
    json!({
        "api_version": key.api_version.as_str(),
        "kind": key.kind.as_str(),
        "name": key.name.as_str(),
    })
}

/// Builds the response object of an apply call.
pub(crate) fn apply_result(result: &ApplyResult) -> Value {
    json!({
        "created": keys_json(&result.created),
        "updated": keys_json(&result.updated),
        "deleted": keys_json(&result.deleted),
        "resource_version": result.resource_version.get(),
    })
}

/// Builds the response object of a status update.
pub(crate) fn status_result(version: ResourceVersion) -> Value {
    json!({ "resource_version": version.get() })
}

/// Builds the response object of a finalizer update.
pub(crate) fn finalizer_result(result: &FinalizerResult) -> Value {
    json!({
        "api_version": result.key.api_version.as_str(),
        "kind": result.key.kind.as_str(),
        "name": result.key.name.as_str(),
        "resource_version": result.resource_version.get(),
    })
}

/// Builds the NDJSON event object for one store watch event without columns.
pub(crate) fn watch_event(definition: &Definition, event: &WatchEvent) -> Value {
    match *event {
        WatchEvent::Added(ref snapshot) => {
            resource_event("added", definition, &snapshot.key, &snapshot.resource)
        }
        WatchEvent::Modified(ref snapshot) => {
            resource_event("modified", definition, &snapshot.key, &snapshot.resource)
        }
        WatchEvent::Deleted(ref snapshot) => {
            resource_event("deleted", definition, &snapshot.key, &snapshot.resource)
        }
        WatchEvent::Bookmark(version) => json!({
            "type": "bookmark",
            "resource_version": version.get(),
        }),
        WatchEvent::Resync => json!({ "type": "resync" }),
    }
}

fn definition_json(definition: &Definition) -> Value {
    let short_names = definition
        .short_names
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let print_columns = definition
        .print_columns
        .iter()
        .map(|column| column.name.as_str())
        .collect::<Vec<_>>();

    json!({
        "api_version": definition.api_version.as_str(),
        "kind": definition.kind.as_str(),
        "plural": definition.plural.as_str(),
        "singular": definition.singular.as_str(),
        "short_names": short_names,
        "status": definition.status,
        "conditions": definition.conditions,
        "cardinality": definition.cardinality().as_str(),
        "print_columns": print_columns,
    })
}

fn columns_value(definition: &Definition, root: &Value) -> Value {
    let columns = definition
        .print_columns
        .iter()
        .map(|column| {
            let mut entry = Map::new();
            entry.insert(String::from("name"), Value::String(column.name.clone()));
            entry.insert(String::from("value"), column.evaluate(root).clone());
            Value::Object(entry)
        })
        .collect();

    Value::Array(columns)
}

fn keys_json(keys: &[ResourceKey]) -> Value {
    let list = keys.iter().map(key_json).collect::<Vec<_>>();

    Value::Array(list)
}

fn resource_event(
    event_type: &str,
    definition: &Definition,
    key: &ResourceKey,
    stored: &Resource,
) -> Value {
    json!({
        "type": event_type,
        "resource": resource(definition, key, stored, false),
    })
}
