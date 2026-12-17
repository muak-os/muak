//! JSON wire shapes for the catalog, resources, columns, write results and watch events.

use reconcile_core::definition::{ColumnValue, Definition, PrintColumn};
use reconcile_core::key::{Key, Kind};
use reconcile_core::meta::ResourceVersion;
use reconcile_core::owner;
use reconcile_core::registry::Registry;
use reconcile_store::events::WatchEvent;
use reconcile_store::store::ApplyResult;
use reconcile_store::views::ResourceView;
use serde_json::{Map, Value, json};

use crate::codec::KindJson;
use crate::errors::ApiError;

/// Builds the `GET /apis` catalog object listing every registered kind in registry order.
#[must_use = "the catalog must be serialized"]
pub fn catalog(registry: Registry) -> Value {
    let kinds = registry
        .definitions()
        .iter()
        .map(definition_json)
        .collect::<Vec<_>>();

    json!({ "kinds": kinds })
}

/// Builds one stored resource's JSON, optional print columns, and `status` only for kinds with a status subresource.
///
/// # Errors
///
/// Returns [`ApiError::Internal`] when the codec cannot encode the stored spec or status type.
pub fn resource_json(
    definition: &Definition,
    codec: &dyn KindJson,
    view: &ResourceView,
    columns: bool,
) -> Result<Value, ApiError> {
    let spec = codec.encode_spec(view.spec()).ok_or(ApiError::Internal)?;
    let status = if definition.status() {
        Some(
            codec
                .encode_status(view.status())
                .ok_or(ApiError::Internal)?,
        )
    } else {
        None
    };
    let meta = view.meta();
    let finalizers = meta.finalizers.iter().copied().collect::<Vec<_>>();
    let owner_refs = meta
        .owner_refs
        .iter()
        .map(owner_ref_json)
        .collect::<Vec<_>>();
    let deletion_timestamp = meta
        .deletion_timestamp
        .map_or(Value::Null, |timestamp| Value::from(timestamp.get()));

    let mut object = Map::new();
    object.insert(
        "api_version".to_owned(),
        Value::String(definition.api_version().as_str().to_owned()),
    );
    object.insert(
        "kind".to_owned(),
        Value::String(definition.kind().as_str().to_owned()),
    );
    object.insert(
        "name".to_owned(),
        Value::String(meta.key.name.as_str().to_owned()),
    );
    object.insert("uid".to_owned(), Value::from(meta.uid.get()));
    object.insert("generation".to_owned(), Value::from(meta.generation.get()));
    object.insert(
        "resource_version".to_owned(),
        Value::from(meta.resource_version.get()),
    );
    object.insert(
        "observed_generation".to_owned(),
        Value::from(meta.observed_generation.get()),
    );
    object.insert("deletion_timestamp".to_owned(), deletion_timestamp);
    object.insert("finalizers".to_owned(), json!(finalizers));
    object.insert("owner_refs".to_owned(), Value::Array(owner_refs));
    object.insert("created_at".to_owned(), Value::from(meta.created_at.get()));
    object.insert("updated_at".to_owned(), Value::from(meta.updated_at.get()));
    object.insert("spec".to_owned(), spec);
    if let Some(status) = status {
        object.insert("status".to_owned(), status);
    }
    if columns {
        object.insert("columns".to_owned(), columns_json(definition, view));
    }

    Ok(Value::Object(object))
}

/// Builds the response object of an apply call with each key's `api_version` resolved from its kind.
///
/// # Errors
///
/// Returns [`ApiError::Internal`] when the store returned a key whose kind is not registered.
pub fn apply_result_json(registry: Registry, result: &ApplyResult) -> Result<Value, ApiError> {
    let created = key_list_json(registry, &result.created)?;
    let updated = key_list_json(registry, &result.updated)?;
    let deleted = key_list_json(registry, &result.deleted)?;

    Ok(json!({
        "created": created,
        "updated": updated,
        "deleted": deleted,
        "resource_version": result.resource_version.get(),
    }))
}

/// Builds the identity object of one resource key.
///
/// # Errors
///
/// Returns [`ApiError::Internal`] when the key's kind is not registered.
pub fn key_json(registry: Registry, key: &Key) -> Result<Value, ApiError> {
    let definition = definition_for_kind(registry, key.kind)?;

    Ok(json!({
        "api_version": definition.api_version().as_str(),
        "kind": key.kind.as_str(),
        "name": key.name.as_str(),
    }))
}

/// Builds the NDJSON event object for one store watch event.
///
/// # Errors
///
/// Returns [`ApiError::Internal`] when the codec cannot encode the stored spec or status type.
pub fn watch_event_json(
    definition: &Definition,
    codec: &dyn KindJson,
    event: &WatchEvent,
) -> Result<Value, ApiError> {
    match *event {
        WatchEvent::Added(ref view) => resource_event("added", definition, codec, view),
        WatchEvent::Modified { ref new } => resource_event("modified", definition, codec, new),
        WatchEvent::Deleted(ref view) => resource_event("deleted", definition, codec, view),
        WatchEvent::Bookmark(version) => Ok(bookmark_event(version)),
        WatchEvent::Resync => Ok(resync_event()),
    }
}

/// Builds a bookmark event carrying the current resource version.
#[must_use = "the bookmark must be serialized"]
pub fn bookmark_event(version: ResourceVersion) -> Value {
    let mut object = Map::new();
    object.insert("type".to_owned(), Value::String(String::from("bookmark")));
    object.insert("resource_version".to_owned(), Value::from(version.get()));

    Value::Object(object)
}

/// Builds the terminal resync event instructing the client to relist and reopen the watch.
#[must_use = "the resync notice must be serialized"]
pub fn resync_event() -> Value {
    let mut object = Map::new();
    object.insert("type".to_owned(), Value::String(String::from("resync")));

    Value::Object(object)
}

fn definition_json(definition: &Definition) -> Value {
    let print_columns = definition
        .print_columns()
        .iter()
        .map(|column| column.name)
        .collect::<Vec<_>>();

    json!({
        "api_version": definition.api_version().as_str(),
        "kind": definition.kind().as_str(),
        "plural": definition.plural(),
        "singular": definition.singular(),
        "short_names": definition.short_names(),
        "status": definition.status(),
        "deprecated": definition.deprecated(),
        "print_columns": print_columns,
    })
}

fn columns_json(definition: &Definition, view: &ResourceView) -> Value {
    let columns = definition
        .print_columns()
        .iter()
        .map(|column| column_json(column, view))
        .collect::<Vec<_>>();

    Value::Array(columns)
}

fn column_json(column: &PrintColumn, view: &ResourceView) -> Value {
    let value = (column.value)(view.spec(), view.status());
    let mut object = Map::new();
    object.insert("name".to_owned(), Value::String(column.name.to_owned()));
    object.insert("value".to_owned(), column_value_json(value));

    Value::Object(object)
}

fn column_value_json(value: ColumnValue) -> Value {
    match value {
        ColumnValue::Bool(value) => Value::Bool(value),
        ColumnValue::Number(value) => Value::from(value),
        ColumnValue::Text(value) => Value::String(value.as_str().to_owned()),
    }
}

fn owner_ref_json(reference: &owner::Ref) -> Value {
    json!({
        "uid": reference.uid.get(),
        "kind": reference.kind.as_str(),
        "name": reference.name.as_str(),
    })
}

fn key_list_json(registry: Registry, keys: &[Key]) -> Result<Value, ApiError> {
    let mut list = Vec::with_capacity(keys.len());
    for key in keys {
        list.push(key_json(registry, key)?);
    }

    Ok(Value::Array(list))
}

fn definition_for_kind(registry: Registry, kind: Kind) -> Result<&'static Definition, ApiError> {
    registry
        .definitions()
        .iter()
        .find(|definition| definition.kind() == kind)
        .ok_or(ApiError::Internal)
}

fn resource_event(
    event_type: &str,
    definition: &Definition,
    codec: &dyn KindJson,
    view: &ResourceView,
) -> Result<Value, ApiError> {
    let resource = resource_json(definition, codec, view, false)?;
    let mut object = Map::new();
    object.insert("type".to_owned(), Value::String(event_type.to_owned()));
    object.insert("resource".to_owned(), resource);

    Ok(Value::Object(object))
}
