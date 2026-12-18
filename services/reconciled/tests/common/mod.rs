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
/// Fabric API version used by the Device fixture.
pub const DEVICE_API: &str = "fabric.muak.dev/v1alpha1";
/// Device kind name.
pub const DEVICE_KIND: &str = "Device";

/// Link definition entry without the document envelope.
pub const LINK_ENTRY: &str = r#"[[definition]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
plural = "links"
singular = "link"
short_names = ["ln"]
status = true
conditions = true
cardinality = "many"

[definition.name_schema]
type = "string"
minLength = 1
maxLength = 15
forbiddenCharacters = "/:"
forbidWhitespace = true
not = { enum = [".", ".."] }

[definition.spec_schema]
type = "object"
additionalProperties = false
required = ["type"]

[definition.spec_schema.properties.type]
type = "string"
enum = ["dummy"]

[definition.spec_schema.properties.up]
type = "boolean"
default = false

[definition.spec_schema.properties.mtu]
type = "integer"
minimum = 576
maximum = 65535

[definition.status_schema]
type = "object"
additionalProperties = false

[definition.status_schema.properties.ready]
type = "boolean"

[definition.status_schema.properties.exists]
type = "boolean"

[definition.status_schema.properties.admin]
type = "boolean"

[definition.status_schema.properties.mtu]
type = "integer"

[[definition.print_columns]]
name = "Ready"
path = "status.ready"

[[definition.print_columns]]
name = "Admin"
path = "status.admin"
"#;

/// Device definition entry without the document envelope.
pub const DEVICE_ENTRY: &str = r#"[[definition]]
api_version = "fabric.muak.dev/v1alpha1"
kind = "Device"
plural = "devices"
singular = "device"
short_names = ["dev"]
cardinality = "single"

[definition.spec_schema]
type = "object"
additionalProperties = false

[definition.spec_schema.properties.value]
type = "string"
default = "off"
"#;

/// Valid snapshot containing one Link resource.
pub const SNAPSHOT: &str = r#"
api_version = "muak.dev/v1"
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
api_version = "muak.dev/v1"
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

/// Fixed clock stamping every test write with 7.
#[must_use = "the fixture clock must be used"]
pub const fn fixed_clock() -> Timestamp {
    Timestamp::new(7)
}

/// Builds a definition document from definition entry snippets.
#[must_use = "the fixture document must be written"]
pub fn definition_file(entries: &[&str]) -> String {
    let mut source = String::from("api_version = \"muak.dev/v1\"\n\n");
    for entry in entries {
        source.push_str(entry);
        source.push('\n');
    }

    source
}

/// Builds extension metadata claiming the same kinds for controller and executor.
#[must_use = "the fixture metadata must be written"]
pub fn extension_metadata(name: &str, kinds: &[&str]) -> String {
    extension_metadata_roles(name, kinds, kinds)
}

/// Builds extension metadata with separate controller and executor kind lists.
#[must_use = "the fixture metadata must be written"]
pub fn extension_metadata_roles(name: &str, controller: &[&str], executor: &[&str]) -> String {
    let controller = quoted_list(controller);
    let executor = quoted_list(executor);

    format!(
        r#"api_version = "muak.dev/v1"
name = "{name}"

[controller]
name = "{name}-controller"
binary = "/sbin/{name}-controller"
service = "{name}-controller.service"
kinds = [{controller}]

[executor]
name = "{name}-executor"
binary = "/sbin/{name}-executor"
service = "{name}-executor.service"
kinds = [{executor}]
"#
    )
}

/// Creates an extension directory with definition and metadata files.
///
/// # Panics
///
/// Panics when the files cannot be written.
pub fn write_extension(root: &Path, name: &str, definition: &str, metadata: &str) {
    let directory = root.join(name);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("definition.toml"), definition).unwrap();
    std::fs::write(directory.join("extension.toml"), metadata).unwrap();
}

/// Builds a configuration with the Link extension installed under a temporary root.
///
/// # Panics
///
/// Panics when the extension fixture cannot be written.
#[must_use = "the configuration must be used to start the API"]
pub fn link_config(directory: &TempDir) -> Config {
    let extensions = directory.path().join("extensions");
    let definition = definition_file(&[LINK_ENTRY]);
    let metadata = extension_metadata("network", &["network.muak.dev/v1alpha1/Link"]);
    write_extension(&extensions, "network", &definition, &metadata);

    Config::new(
        directory.path().join("run/reconciled.sock"),
        extensions,
        directory.path().join("state/resources.toml"),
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

/// Serializes JSON apply documents into a request body.
///
/// # Panics
///
/// Panics when the documents cannot be serialized.
#[must_use = "the request body must be sent"]
pub fn apply_body(documents: &[Value]) -> Vec<u8> {
    serde_json::to_vec(documents).unwrap()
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

fn quoted_list(kinds: &[&str]) -> String {
    kinds
        .iter()
        .map(|kind| format!("\"{kind}\""))
        .collect::<Vec<_>>()
        .join(", ")
}
