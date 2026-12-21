//! Shared fixtures for the reconcile-api integration tests.

#![cfg(test)]

extern crate alloc;

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use reconcile_api::api::Api;
use reconcile_api::errors::ApiError;
use reconcile_api::types::{NoPersistence, Persistence, Precondition};
use reconcile_core::definition::Definition;
use reconcile_core::meta::{ResourceVersion, Timestamp, Uid};
use reconcile_core::registry::Registry;
use reconcile_store::failure::PersistError;
use reconcile_store::store::Store;
use serde_json::{Map, Value, json};

/// API version shared by Link and Device.
pub const LINK_API: &str = "network.reconcile.dev/v1alpha1";
/// Kind of the status-enabled test resource.
pub const LINK_KIND: &str = "Link";
/// Kind of the single-cardinality test resource.
pub const DEVICE_KIND: &str = "Device";
/// API version of the status-less test resource.
pub const PLAIN_API: &str = "example.reconcile.dev/v1";
/// Kind of the status-less test resource.
pub const PLAIN_KIND: &str = "Plain";

/// Persistence sink capturing every saved snapshot.
#[derive(Default)]
pub struct Capturing {
    /// Saved snapshots in call order.
    pub snapshots: Mutex<Vec<Value>>,
}

impl Persistence for Capturing {
    fn save(&self, snapshot: &Value) -> Result<(), PersistError> {
        let Ok(mut snapshots) = self.snapshots.lock() else {
            return Err(PersistError::new("snapshot lock poisoned"));
        };
        snapshots.push(snapshot.clone());

        Ok(())
    }
}

/// Persistence sink that can be toggled to fail.
#[derive(Default)]
pub struct Switch {
    /// Whether saves should fail.
    pub fail: AtomicBool,
    /// Saved snapshots in call order.
    pub snapshots: Mutex<Vec<Value>>,
}

impl Switch {
    /// Sets whether subsequent saves fail.
    pub fn set_fail(&self, fail: bool) {
        self.fail.store(fail, Ordering::SeqCst);
    }
}

impl Persistence for Switch {
    fn save(&self, snapshot: &Value) -> Result<(), PersistError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(PersistError::new("disk full"));
        }
        let Ok(mut snapshots) = self.snapshots.lock() else {
            return Err(PersistError::new("snapshot lock poisoned"));
        };
        snapshots.push(snapshot.clone());

        Ok(())
    }
}

/// Builds the shared test registry with Link, Device, and Plain definitions.
///
/// # Panics
///
/// Panics when the fixture definitions are rejected.
#[must_use = "test fixture must be used"]
pub fn registry() -> Registry {
    let link = json!({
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
            {"name": "Admin", "path": "status.admin"},
            {"name": "Mtu", "path": "status.mtu"},
            {"name": "Type", "path": "spec.type"},
            {"name": "Missing", "path": "status.missing"},
            {"name": "Condition", "path": "status.conditions[type=Ready].status"}
        ]
    });
    let device = json!({
        "api_version": LINK_API,
        "kind": DEVICE_KIND,
        "plural": "devices",
        "singular": "device",
        "short_names": ["dev"],
        "cardinality": "single",
        "spec_schema": {
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "value": {"type": "string", "default": "off"}
            }
        },
        "print_columns": [{"name": "Value", "path": "spec.value"}]
    });
    let plain = json!({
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
        },
        "print_columns": [
            {"name": "Value", "path": "spec.value"},
            {"name": "Spec", "path": "spec"}
        ]
    });
    let definitions = vec![
        Definition::parse(&link).unwrap(),
        Definition::parse(&device).unwrap(),
        Definition::parse(&plain).unwrap(),
    ];

    Registry::from_definitions(definitions).unwrap()
}

/// Builds an empty store backed by the shared test registry.
#[must_use = "test fixture must be used"]
pub fn store() -> Store {
    Store::new(registry())
}

/// Fixed clock stamping every test write with 5.
#[must_use = "test fixture must be used"]
pub const fn fixed_clock() -> Timestamp {
    Timestamp::new(5)
}

/// Alternative fixed clock stamping every test write with 42.
#[must_use = "test fixture must be used"]
pub const fn later_clock() -> Timestamp {
    Timestamp::new(42)
}

/// Builds a service with the fixed clock and no persistence.
#[must_use = "test fixture must be used"]
pub fn api() -> Api {
    Api::new(store(), Arc::new(NoPersistence)).with_clock(fixed_clock)
}

/// Builds a service with the later clock and no persistence.
#[must_use = "test fixture must be used"]
pub fn later_api() -> Api {
    Api::new(store(), Arc::new(NoPersistence)).with_clock(later_clock)
}

/// Builds a service capturing snapshots with the fixed clock.
#[must_use = "test fixture must be used"]
pub fn capturing_api() -> (Api, Arc<Capturing>) {
    let persistence = Arc::new(Capturing::default());
    let api = Api::new(store(), shared(Arc::clone(&persistence))).with_clock(fixed_clock);

    (api, persistence)
}

/// Builds a service with toggleable persistence and the fixed clock.
#[must_use = "test fixture must be used"]
pub fn switch_api() -> (Api, Arc<Switch>) {
    let persistence = Arc::new(Switch::default());
    let api = Api::new(store(), shared(Arc::clone(&persistence))).with_clock(fixed_clock);

    (api, persistence)
}

fn shared<T: Persistence + 'static>(persistence: Arc<T>) -> Arc<dyn Persistence> {
    persistence
}

/// Builds one apply document object.
#[must_use = "test fixture must be used"]
pub fn document(api_version: &str, kind: &str, name: &str, spec: Value) -> Value {
    let mut object = Map::new();
    object.insert(
        String::from("api_version"),
        Value::String(String::from(api_version)),
    );
    object.insert(String::from("kind"), Value::String(String::from(kind)));
    object.insert(String::from("name"), Value::String(String::from(name)));
    object.insert(String::from("spec"), spec);

    Value::Object(object)
}

/// Builds a Link apply document with the required type field.
#[must_use = "test fixture must be used"]
pub fn link_document(name: &str, extra: Value) -> Value {
    let mut spec = json!({"type": "dummy"});
    if let (Some(target), Value::Object(extra_object)) = (spec.as_object_mut(), extra) {
        for (key, value) in extra_object {
            target.insert(key, value);
        }
    }

    document(LINK_API, LINK_KIND, name, spec)
}

/// Builds a TOML apply body from document objects that share one API version.
///
/// Every test kind is encoded under its plural alias, which is the lowercase kind with an
/// `s` suffix, so `Link` becomes `[[links]]` and unknown kinds stay expressible. Only
/// many-cardinality kinds are supported; the single-cardinality `Device` kind is rejected.
///
/// # Panics
///
/// Panics when the documents mix API versions, when an entry is malformed, when a document
/// uses the single-cardinality `Device` kind, or when the resulting file cannot be encoded
/// as TOML.
#[must_use = "test fixture must be used"]
pub fn apply_toml_body(documents: &[Value]) -> Vec<u8> {
    let first = documents
        .first()
        .expect("an apply body needs at least one document");
    let version = first["api_version"]
        .as_str()
        .expect("api_version must be a string");
    let mut root = Map::new();
    root.insert(
        String::from("api_version"),
        Value::String(String::from(version)),
    );
    for document in documents {
        assert_eq!(
            document["api_version"].as_str(),
            Some(version),
            "TOML resource files carry exactly one api_version"
        );
        insert_entry(&mut root, document);
    }
    let source = reconcile_toml::convert::encode_value(&Value::Object(root))
        .unwrap_or_else(|error| panic!("apply body must encode as TOML: {error}"));

    source.into_bytes()
}

fn insert_entry(root: &mut Map<String, Value>, document: &Value) {
    let kind = document["kind"]
        .as_str()
        .expect("document kind must be a string");
    let name = document["name"]
        .as_str()
        .expect("document name must be a string");
    let spec = document["spec"]
        .as_object()
        .expect("document spec must be an object");
    let mut entry = spec.clone();
    entry.insert(String::from("name"), Value::String(String::from(name)));
    assert_ne!(
        kind, DEVICE_KIND,
        "apply_toml_body supports many-cardinality kinds only, not the single-cardinality {DEVICE_KIND}"
    );
    let alias = format!("{}s", kind.to_lowercase());
    let entries = root
        .entry(alias)
        .or_insert_with(|| Value::Array(Vec::new()));
    let Some(items) = entries.as_array_mut() else {
        panic!("collection alias must hold an array of tables");
    };
    items.push(Value::Object(entry));
}

/// Builds a status update body.
///
/// # Panics
///
/// Panics when the body cannot be serialized.
#[must_use = "test fixture must be used"]
pub fn status_body(observed_generation: u64, status: Value) -> Vec<u8> {
    let mut object = Map::new();
    object.insert(
        String::from("observed_generation"),
        Value::from(observed_generation),
    );
    object.insert(String::from("status"), status);
    serde_json::to_vec(&Value::Object(object)).unwrap()
}

/// Builds a finalizer update body.
///
/// # Panics
///
/// Panics when the body cannot be serialized.
#[must_use = "test fixture must be used"]
pub fn finalizers_body(finalizers: &[&str]) -> Vec<u8> {
    serde_json::to_vec(&json!({"finalizers": finalizers})).unwrap()
}

/// Builds a precondition from optional raw pins.
#[must_use = "test fixture must be used"]
pub fn precondition(uid: Option<u64>, resource_version: Option<u64>) -> Precondition {
    Precondition::new(
        uid.map(Uid::new),
        resource_version.map(ResourceVersion::new),
    )
}

/// Builds one standard condition object.
#[must_use = "test fixture must be used"]
pub fn condition(condition_type: &str, status: &str) -> Value {
    json!({
        "type": condition_type,
        "status": status,
        "reason": "Reason",
        "message": "message",
        "observed_generation": 1_u64,
        "last_transition_time": 5_u64
    })
}

/// Extracts the `BadRequest` message from an error.
///
/// # Panics
///
/// Panics when the error is not a bad request.
#[must_use = "test fixture must be used"]
pub fn bad_message(error: ApiError) -> String {
    let ApiError::BadRequest { message } = error else {
        panic!("expected a bad request error, got {error:?}");
    };

    message
}

/// Extracts the document and field failures from an `Invalid` error.
///
/// # Panics
///
/// Panics when the error is not an invalid error.
#[must_use = "test fixture must be used"]
pub fn invalid_parts(error: ApiError) -> (Option<String>, Vec<(String, String)>) {
    let ApiError::Invalid { document, errors } = error else {
        panic!("expected an invalid error, got {error:?}");
    };
    let entries = errors
        .iter()
        .map(|error| {
            (
                String::from(error.field.as_str()),
                String::from(error.reason.as_str()),
            )
        })
        .collect();

    (document, entries)
}

/// Returns list item names in response order.
///
/// # Panics
///
/// Panics when the list response is malformed.
#[must_use = "test fixture must be used"]
pub fn item_names(list: &Value) -> Vec<String> {
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| String::from(item["name"].as_str().unwrap()))
        .collect()
}

/// Converts validation pairs into owned strings.
#[must_use = "test fixture must be used"]
pub fn expected(entries: &[(&str, &str)]) -> Vec<(String, String)> {
    entries
        .iter()
        .map(|entry| (String::from(entry.0), String::from(entry.1)))
        .collect()
}
