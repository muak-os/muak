//! Direct JSON wire shapes for catalog, resources, keys, results, error envelopes, and watch events.

use reconcile_core::definition::Definition;
use reconcile_core::failure::{ValidationError, ValidationErrors};
use reconcile_core::meta::{Resource, ResourceKey, ResourceVersion, Uid};
use reconcile_core::registry::Registry;
use reconcile_store::events::WatchEvent;
use reconcile_store::types::{ApplyResult, FinalizerResult};
use serde_json::{Map, Value, json};

use crate::error::ApiError;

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
    let mut object = reconcile_core::object::resource(key, stored);
    if !object.contains_key("deletion_timestamp") {
        object.insert(String::from("deletion_timestamp"), Value::Null);
    }
    if definition.has_status() {
        let status = stored
            .status
            .clone()
            .unwrap_or_else(|| Value::Object(Map::new()));
        object.insert(String::from("status"), status);
    } else {
        object.remove("status");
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
        "deleted": [],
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

/// Builds the optional `details` object of an error envelope.
pub(crate) fn error_details(error: &ApiError) -> Option<Value> {
    match *error {
        ApiError::Invalid {
            ref document,
            ref errors,
        } => Some(invalid_details(document.as_deref(), errors)),
        ApiError::Conflict {
            uid,
            resource_version,
        } => Some(conflict_details(uid, resource_version)),
        ApiError::BadRequest { .. }
        | ApiError::NotFound
        | ApiError::Forbidden
        | ApiError::Gone
        | ApiError::RequestTooLarge
        | ApiError::Internal => None,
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

fn invalid_details(document: Option<&str>, errors: &ValidationErrors) -> Value {
    let mut details = Map::new();
    if let Some(document) = document {
        details.insert(
            String::from("document"),
            Value::String(String::from(document)),
        );
    }
    let list = errors.iter().map(error_entry).collect();
    details.insert(String::from("errors"), Value::Array(list));

    Value::Object(details)
}

fn conflict_details(uid: Uid, resource_version: ResourceVersion) -> Value {
    let mut details = Map::new();
    details.insert(String::from("uid"), Value::from(uid.get()));
    details.insert(
        String::from("resource_version"),
        Value::from(resource_version.get()),
    );

    Value::Object(details)
}

fn error_entry(error: &ValidationError) -> Value {
    let mut entry = Map::new();
    entry.insert(
        String::from("field"),
        Value::String(String::from(error.field.as_str())),
    );
    entry.insert(
        String::from("reason"),
        Value::String(String::from(error.reason.as_str())),
    );

    Value::Object(entry)
}
