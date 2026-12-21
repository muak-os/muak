//! Shared fixtures for the reconciled integration tests.

#![cfg(test)]

use std::path::Path;

use reconcile_core::meta::Timestamp;
use reconciled::Config;
use serde_json::{Value, json};
use tempfile::TempDir;

/// Network API version used by the Link fixture.
pub const LINK_API: &str = "network.muak.dev/v1alpha1";
/// Link kind name.
pub const LINK_KIND: &str = "Link";
/// Media type accepted by the TOML apply route.
pub const TOML_CONTENT_TYPE: &str = "application/toml";
/// Fabric API version used by the Device fixture.
pub const DEVICE_API: &str = "fabric.muak.dev/v1alpha1";
/// Device kind name.
pub const DEVICE_KIND: &str = "Device";

/// Flattened Link definition file contents.
pub const LINK_DEFINITION: &str = r#"api_version = "network.muak.dev/v1alpha1"
kind = "Link"
plural = "links"
singular = "link"
short_names = ["ln"]
status = true
conditions = true
cardinality = "many"

[name_schema]
type = "string"
minLength = 1
maxLength = 15
forbiddenCharacters = "/:"
forbidWhitespace = true
not = { enum = [".", ".."] }

[spec_schema]
type = "object"
additionalProperties = false
required = ["type"]

[spec_schema.properties.type]
type = "string"
enum = ["dummy"]

[spec_schema.properties.up]
type = "boolean"
default = false

[spec_schema.properties.mtu]
type = "integer"
minimum = 576
maximum = 65535

[status_schema]
type = "object"
additionalProperties = false

[status_schema.properties.ready]
type = "boolean"

[status_schema.properties.exists]
type = "boolean"

[status_schema.properties.admin]
type = "boolean"

[status_schema.properties.mtu]
type = "integer"

[[print_columns]]
name = "Ready"
path = "status.ready"

[[print_columns]]
name = "Admin"
path = "status.admin"
"#;

/// Flattened Device definition file contents.
pub const DEVICE_DEFINITION: &str = r#"api_version = "fabric.muak.dev/v1alpha1"
kind = "Device"
plural = "devices"
singular = "device"
short_names = ["dev"]
cardinality = "single"

[spec_schema]
type = "object"
additionalProperties = false

[spec_schema.properties.value]
type = "string"
default = "off"
"#;

/// Valid snapshot containing one Link resource.
pub const SNAPSHOT: &str = r#"
api_version = "reconcile.dev/v1"
resource_version = 3
next_uid = 2

[[resource]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
name = "muak-dummy0"
uid = 1
generation = 1
resource_version = 3
observed_generation = 1
finalizers = []
created_at = 123000
updated_at = 123456

[resource.spec]
type = "dummy"
up = true
mtu = 1500

[resource.status]
ready = true
exists = true
admin = true
mtu = 1500
"#;

/// Snapshot containing one known Link and one unregistered Widget resource.
pub const UNKNOWN_SNAPSHOT: &str = r#"
api_version = "reconcile.dev/v1"
resource_version = 3
next_uid = 3

[[resource]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
name = "muak-dummy0"
uid = 1
generation = 1
resource_version = 3
observed_generation = 1
finalizers = []
created_at = 123000
updated_at = 123456

[resource.spec]
type = "dummy"
up = true
mtu = 1500

[resource.status]
ready = true

[[resource]]
api_version = "future.muak.dev/v1"
kind = "Widget"
name = "one"
uid = 2
generation = 2
resource_version = 2
observed_generation = 2
finalizers = []
created_at = 10
updated_at = 20

[resource.spec]
size = 4
"#;

const LINK_COLLECTION: &str = "links";

/// Fixed clock stamping every test write with 7.
#[must_use = "the fixture clock must be used"]
pub const fn fixed_clock() -> Timestamp {
    Timestamp::new(7)
}

/// Writes one flattened definition file under a definitions root.
///
/// # Panics
///
/// Panics when the parent directories or file cannot be created.
pub fn write_definition_file(root: &Path, relative: &str, source: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, source).unwrap();
}

/// Builds a configuration with the Link definition installed under a temporary root.
///
/// # Panics
///
/// Panics when the definition fixture cannot be written.
#[must_use = "the configuration must be used to start the API"]
pub fn link_config(directory: &TempDir) -> Config {
    let definitions = directory.path().join("definitions");
    write_definition_file(&definitions, "network/link.toml", LINK_DEFINITION);

    Config::new(
        directory.path().join("run/reconciled.sock"),
        directory.path().join("run/reconciled-grpc.sock"),
        definitions,
        directory.path().join("state/store.toml"),
    )
    .with_clock(fixed_clock)
}

/// Builds one Link apply document with the required type field.
#[must_use = "the fixture document must be serialized"]
pub fn link_document(name: &str) -> Value {
    json!({
        "api_version": LINK_API,
        "kind": LINK_KIND,
        "name": name,
        "spec": {"type": "dummy"}
    })
}

/// Serializes Link apply documents into a TOML resource-file request body.
///
/// # Panics
///
/// Panics when a document has a missing or non-string `api_version`, when the documents do not all
/// share the file-level `api_version`, when a document kind is not `Link`, when a document `spec`
/// is not an object, or when the body cannot be encoded.
#[must_use = "the request body must be sent"]
pub fn apply_body(documents: &[Value]) -> Vec<u8> {
    let file_api_version = documents.first().map_or(LINK_API, document_api_version);
    let entries = documents
        .iter()
        .map(|document| link_entry(document, file_api_version))
        .collect();
    let mut file = serde_json::Map::new();
    file.insert(
        String::from("api_version"),
        Value::String(String::from(file_api_version)),
    );
    file.insert(String::from(LINK_COLLECTION), Value::Array(entries));

    reconcile_toml::convert::encode_value(&Value::Object(file))
        .unwrap()
        .into_bytes()
}

/// Serializes a status update body.
///
/// # Panics
///
/// Panics when the body cannot be serialized.
#[must_use = "the request body must be sent"]
pub fn status_body(observed_generation: u64, status: &Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "observed_generation": observed_generation,
        "status": status
    }))
    .unwrap()
}

/// Serializes a finalizer update body.
///
/// # Panics
///
/// Panics when the body cannot be serialized.
#[must_use = "the request body must be sent"]
pub fn finalizers_body(finalizers: &[&str]) -> Vec<u8> {
    serde_json::to_vec(&json!({ "finalizers": finalizers })).unwrap()
}

fn link_entry(document: &Value, file_api_version: &str) -> Value {
    assert_eq!(
        document_api_version(document),
        file_api_version,
        "every apply document must share the file-level api_version"
    );
    assert_eq!(
        document["kind"],
        json!(LINK_KIND),
        "apply fixtures only build Link documents"
    );
    let mut entry = document["spec"].as_object().unwrap().clone();
    entry.insert(String::from("name"), document["name"].clone());

    Value::Object(entry)
}

fn document_api_version(document: &Value) -> &str {
    document["api_version"].as_str().unwrap()
}
