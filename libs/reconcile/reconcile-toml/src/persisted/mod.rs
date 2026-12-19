//! Persisted store snapshot TOML codec and atomic file helpers.

mod file;

use std::path::Path;

use serde_json::Value;

use crate::convert::{encode_value, parse_value};
use crate::failure::CodecError;

/// Parses a persisted snapshot TOML document into a JSON value.
///
/// # Errors
///
/// Returns [`CodecError`] for malformed TOML or unsupported TOML values.
pub fn parse_snapshot_value(source: &str) -> Result<Value, CodecError> {
    parse_value(source)
}

/// Encodes a snapshot JSON value as a TOML document.
///
/// # Errors
///
/// Returns [`CodecError`] when values cannot be represented in TOML.
pub fn encode_snapshot_value(snapshot: &Value) -> Result<String, CodecError> {
    encode_value(snapshot)
}

/// Loads a persisted snapshot file, returning `None` when the file does not exist.
///
/// # Errors
///
/// Returns [`CodecError`] when reading fails, the file is empty, or its contents
/// are not valid TOML.
pub fn load_snapshot(path: &Path) -> Result<Option<Value>, CodecError> {
    file::load_snapshot(path)
}

/// Writes an encoded snapshot atomically through [`fs_atomic_linux::AtomicFile`].
///
/// The parent directory is created when missing because the atomic writer requires
/// it to exist, and the destination is replaced by a single rename.
///
/// # Errors
///
/// Returns [`CodecError`] when the snapshot cannot be encoded in TOML, the path
/// lacks a file name, creating the parent directory fails, or the atomic write
/// fails.
pub fn write_snapshot_atomic(path: &Path, snapshot: &Value) -> Result<(), CodecError> {
    file::write_snapshot_atomic(path, snapshot)
}

#[cfg(test)]
mod tests {
    use serde_json::{Number, Value};

    use super::{encode_snapshot_value, parse_snapshot_value};

    const SNAPSHOT: &str = r#"
api_version = "reconcile.dev/v1"
resource_version = 3
next_uid = 2

[[resource]]
api_version = "network.reconcile.dev/v1alpha1"
kind = "Link"
name = "test-dummy0"
uid = 1
generation = 1
resource_version = 3
observed_generation = 1
deletion_timestamp = 123456
finalizers = ["reconcile.dev/link"]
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

    #[test]
    fn parses_and_round_trips_snapshot_sample() {
        // ARRANGE
        let source = SNAPSHOT;

        // ACT
        let value = parse_snapshot_value(source).unwrap();
        let encoded = encode_snapshot_value(&value).unwrap();
        let reparsed = parse_snapshot_value(&encoded).unwrap();

        // ASSERT
        assert_eq!(
            value.get("api_version").and_then(Value::as_str),
            Some("reconcile.dev/v1")
        );
        assert_eq!(
            value.get("resource_version").and_then(Value::as_i64),
            Some(3)
        );
        assert_eq!(value.get("next_uid").and_then(Value::as_i64), Some(2));
        let resources = value.get("resource").and_then(Value::as_array).unwrap();
        assert_eq!(resources.len(), 1);
        let entry = &resources[0];
        assert_eq!(entry.get("kind").and_then(Value::as_str), Some("Link"));
        assert_eq!(
            entry.get("deletion_timestamp").and_then(Value::as_i64),
            Some(123_456)
        );
        assert_eq!(
            entry
                .get("spec")
                .and_then(|spec| spec.get("mtu"))
                .and_then(Value::as_i64),
            Some(1500)
        );
        assert_eq!(
            entry
                .get("status")
                .and_then(|status| status.get("ready"))
                .and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(reparsed, value);
    }

    #[test]
    fn omits_optional_fields_and_preserves_generic_entries() {
        // ARRANGE
        let source = r#"
api_version = "reconcile.dev/v1"
resource_version = 1
next_uid = 2

[[resource]]
api_version = "future.reconcile.dev/v1"
kind = "Widget"
name = "one"
uid = 1
generation = 2
resource_version = 1
observed_generation = 2
finalizers = []
created_at = 10
updated_at = 20

[resource.spec]
size = 4
"#;

        // ACT
        let value = parse_snapshot_value(source).unwrap();
        let encoded = encode_snapshot_value(&value).unwrap();
        let reparsed = parse_snapshot_value(&encoded).unwrap();

        // ASSERT
        let entry = &value.get("resource").and_then(Value::as_array).unwrap()[0];
        assert!(entry.get("deletion_timestamp").is_none());
        assert!(entry.get("status").is_none());
        assert!(!encoded.contains("deletion_timestamp"));
        assert!(!encoded.contains("[resource.status]"));
        assert!(encoded.contains("finalizers = []"));
        assert_eq!(reparsed, value);
    }

    #[test]
    fn accepts_snapshot_without_resources() {
        // ARRANGE
        let source = "api_version = \"reconcile.dev/v1\"\nresource_version = 0\nnext_uid = 1\n";

        // ACT
        let value = parse_snapshot_value(source).unwrap();
        let encoded = encode_snapshot_value(&value).unwrap();

        // ASSERT
        assert!(value.get("resource").is_none());
        assert_eq!(parse_snapshot_value(&encoded).unwrap(), value);
    }

    #[test]
    fn round_trips_nested_tables_arrays_and_conditions() {
        // ARRANGE
        let source = r#"
api_version = "reconcile.dev/v1"
resource_version = 4
next_uid = 2

[[resource]]
api_version = "network.reconcile.dev/v1alpha1"
kind = "Link"
name = "nested"
uid = 1
generation = 1
resource_version = 4
observed_generation = 1
finalizers = ["reconcile.dev/link"]
created_at = 10
updated_at = 20

[resource.status]
ready = true

[[resource.status.conditions]]
type = "Ready"
status = "True"
reason = "Reconciled"
message = "ok"
observed_generation = 1
last_transition_time = 123456

[[resource.status.conditions]]
type = "Admin"
status = "False"
reason = "Disabled"
message = "no"
observed_generation = 1
last_transition_time = 123457

[resource.spec]
type = "dummy"
tags = ["a", "b"]

[resource.spec.limits]
mtu = 1500
ports = [80, 443]

[[resource.spec.rules]]
name = "first"
values = [1, 2]

[resource.spec.rules.meta]
enabled = true

[[resource.spec.rules]]
name = "second"
values = []
"#;

        // ACT
        let value = parse_snapshot_value(source).unwrap();
        let encoded = encode_snapshot_value(&value).unwrap();
        let reparsed = parse_snapshot_value(&encoded).unwrap();

        // ASSERT
        let entry = &reparsed.get("resource").and_then(Value::as_array).unwrap()[0];
        let spec = entry.get("spec").unwrap();
        assert_eq!(
            spec.get("tags").and_then(Value::as_array).map(Vec::len),
            Some(2)
        );
        assert_eq!(
            spec.get("limits")
                .and_then(|limits| limits.get("mtu"))
                .and_then(Value::as_i64),
            Some(1500)
        );
        let rules = spec.get("rules").and_then(Value::as_array).unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(
            rules[0]
                .get("meta")
                .and_then(|meta| meta.get("enabled"))
                .and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(
            rules[1]
                .get("values")
                .and_then(Value::as_array)
                .map(Vec::len),
            Some(0)
        );
        let conditions = entry
            .get("status")
            .and_then(|status| status.get("conditions"))
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(conditions.len(), 2);
        assert_eq!(
            conditions[0].get("type").and_then(Value::as_str),
            Some("Ready")
        );
        assert_eq!(
            conditions[1].get("status").and_then(Value::as_str),
            Some("False")
        );
        assert_eq!(reparsed, value);
    }

    #[test]
    fn enforces_i64_boundaries_on_codec() {
        // ARRANGE
        let max = i64::MAX;
        let source = format!(
            r#"
api_version = "reconcile.dev/v1"
resource_version = {max}
next_uid = {max}

[[resource]]
api_version = "network.reconcile.dev/v1alpha1"
kind = "Link"
name = "one"
uid = {}
generation = {max}
resource_version = {max}
observed_generation = {max}
deletion_timestamp = {max}
finalizers = ["reconcile.dev/link"]
created_at = {max}
updated_at = {max}

[resource.spec]
type = "dummy"
"#,
            max - 1
        );
        let parsed = parse_snapshot_value(&source).unwrap();
        let mut overflow = parsed.clone();
        overflow["resource_version"] = Value::Number(Number::from(u64::MAX));
        let mut overflow_entry = parsed.clone();
        overflow_entry["resource"][0]["created_at"] = Value::Number(Number::from(u64::MAX));

        // ACT
        let encoded = encode_snapshot_value(&parsed).unwrap();
        let reparsed = parse_snapshot_value(&encoded).unwrap();
        let error = encode_snapshot_value(&overflow).unwrap_err();
        let entry_error = encode_snapshot_value(&overflow_entry).unwrap_err();

        // ASSERT
        assert_eq!(
            parsed.get("resource_version").and_then(Value::as_i64),
            Some(max)
        );
        let entry = &parsed.get("resource").and_then(Value::as_array).unwrap()[0];
        assert_eq!(entry.get("uid").and_then(Value::as_i64), Some(max - 1));
        assert_eq!(entry.get("created_at").and_then(Value::as_i64), Some(max));
        assert_eq!(reparsed, parsed);
        assert_eq!(error.context, "resource_version");
        assert!(error.message.contains("exceeds"));
        assert!(error.message.contains("TOML integer range"));
        assert_eq!(entry_error.context, "resource[0].created_at");
        assert!(entry_error.message.contains("exceeds"));
        assert!(entry_error.message.contains("TOML integer range"));
    }

    #[test]
    fn rejects_malformed_toml_and_non_representable_values() {
        // ARRANGE
        let malformed = "api_version = \n";
        let with_null = serde_json::json!({"api_version": "reconcile.dev/v1", "resource": null});

        // ACT
        let parse_error = parse_snapshot_value(malformed).unwrap_err();
        let encode_error = encode_snapshot_value(&with_null).unwrap_err();

        // ASSERT
        assert_ne!(parse_error.message, "");
        assert_eq!(encode_error.context, "resource");
        assert!(encode_error.message.contains("null"));
    }

    #[test]
    fn encodes_snapshot_deterministically() {
        // ARRANGE
        let value = parse_snapshot_value(SNAPSHOT).unwrap();

        // ACT
        let first = encode_snapshot_value(&value).unwrap();
        let second = encode_snapshot_value(&value).unwrap();

        // ASSERT
        assert_eq!(first, second);
        assert_eq!(parse_snapshot_value(&first).unwrap(), value);
    }
}
