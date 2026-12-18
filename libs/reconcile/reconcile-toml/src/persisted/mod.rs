//! Persisted store snapshot codec and atomic TOML file helpers.

mod entry;
mod field;
mod file;
mod validate;

use std::path::Path;

use serde_json::Value;

use crate::convert::{encode_value, parse_value};
use crate::failure::CodecError;

/// API version required in persisted snapshot envelopes.
pub const SNAPSHOT_API_VERSION: &str = "muak.dev/v1";

/// Parses and validates a persisted snapshot TOML document into a canonical JSON value.
///
/// # Errors
///
/// Returns [`CodecError`] for malformed TOML, unsupported TOML values, or an
/// invalid snapshot document shape or metadata invariants.
pub fn parse_snapshot_value(source: &str) -> Result<Value, CodecError> {
    let value = parse_value(source)?;
    validate::snapshot(&value)?;

    Ok(value)
}

/// Validates a canonical snapshot value and encodes it as a TOML document.
///
/// # Errors
///
/// Returns [`CodecError`] when the snapshot shape or invariants are invalid or
/// values cannot be represented in TOML.
pub fn encode_snapshot_value(snapshot: &Value) -> Result<String, CodecError> {
    validate::snapshot(snapshot)?;

    encode_value(snapshot)
}

/// Loads a persisted snapshot file, returning `None` when the file does not exist.
///
/// # Errors
///
/// Returns [`CodecError`] when reading fails or the file is not a valid snapshot.
pub fn load_snapshot(path: &Path) -> Result<Option<Value>, CodecError> {
    file::load_snapshot(path)
}

/// Writes a validated snapshot atomically through a sibling `.tmp` file and rename.
///
/// # Errors
///
/// Returns [`CodecError`] when the snapshot is invalid, the path lacks a file
/// name, creating the parent directory fails, or writing or renaming the
/// temporary file fails.
pub fn write_snapshot_atomic(path: &Path, snapshot: &Value) -> Result<(), CodecError> {
    file::write_snapshot_atomic(path, snapshot)
}

#[cfg(test)]
mod tests {
    use serde_json::{Number, Value, json};

    use super::{SNAPSHOT_API_VERSION, encode_snapshot_value, parse_snapshot_value};

    const SNAPSHOT: &str = r#"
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
deletion_timestamp = 123456
finalizers = ["muak.dev/link"]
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

    const BASE_RESOURCE: &str = r#"
api_version = "muak.dev/v1"
resource_version = 1
next_uid = 2

[[resource]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
name = "one"
uid = 1
generation = 1
resource_version = 1
observed_generation = 0
finalizers = []
created_at = 10
updated_at = 10

[resource.spec]
type = "dummy"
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
            Some(SNAPSHOT_API_VERSION)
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
api_version = "muak.dev/v1"
resource_version = 1
next_uid = 2

[[resource]]
api_version = "future.muak.dev/v1"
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
        let source = "api_version = \"muak.dev/v1\"\nresource_version = 0\nnext_uid = 1\n";

        // ACT
        let value = parse_snapshot_value(source).unwrap();
        let encoded = encode_snapshot_value(&value).unwrap();

        // ASSERT
        assert!(value.get("resource").is_none());
        assert_eq!(parse_snapshot_value(&encoded).unwrap(), value);
    }

    #[test]
    fn rejects_unknown_and_missing_top_level_fields() {
        // ARRANGE
        let unknown =
            "api_version = \"muak.dev/v1\"\nresource_version = 0\nnext_uid = 1\nextra = 2\n";
        let missing = "api_version = \"muak.dev/v1\"\nnext_uid = 1\n";
        let wrong_version = "api_version = \"muak.dev/v2\"\nresource_version = 0\nnext_uid = 1\n";
        let negative = "api_version = \"muak.dev/v1\"\nresource_version = -1\nnext_uid = 1\n";
        let float = "api_version = \"muak.dev/v1\"\nresource_version = 1.5\nnext_uid = 1\n";
        let not_table = "api_version = 1\n";

        // ACT
        let unknown_error = parse_snapshot_value(unknown).unwrap_err();
        let missing_error = parse_snapshot_value(missing).unwrap_err();
        let version_error = parse_snapshot_value(wrong_version).unwrap_err();
        let negative_error = parse_snapshot_value(negative).unwrap_err();
        let float_error = parse_snapshot_value(float).unwrap_err();
        let table_error = parse_snapshot_value(not_table).unwrap_err();

        // ASSERT
        assert_eq!(unknown_error.context, "extra");
        assert_eq!(unknown_error.message, "unknown field");
        assert_eq!(missing_error.context, "resource_version");
        assert_eq!(missing_error.message, "missing field");
        assert_eq!(version_error.context, "api_version");
        assert!(version_error.message.contains("muak.dev/v1"));
        assert_eq!(negative_error.context, "resource_version");
        assert!(negative_error.message.contains("non-negative"));
        assert_eq!(float_error.context, "resource_version");
        assert!(float_error.message.contains("non-negative integer"));
        assert_eq!(table_error.context, "api_version");
        assert_eq!(table_error.message, "expected a string");
    }

    #[test]
    fn rejects_invalid_resource_entry_shapes() {
        // ARRANGE
        let base = BASE_RESOURCE;
        let unknown = base.replace("updated_at = 10", "updated_at = 10\nextra = true");
        let missing = base.replace("uid = 1\n", "");
        let bad_uid = base.replace("uid = 1", "uid = -1");
        let bad_finalizers = base.replace("finalizers = []", "finalizers = [1]");
        let bad_deletion = base.replace(
            "updated_at = 10",
            "updated_at = 10\ndeletion_timestamp = -5",
        );
        let missing_spec = base.replace("[resource.spec]\ntype = \"dummy\"", "");
        let bad_spec = base.replace(
            "[resource.spec]\ntype = \"dummy\"",
            "spec = \"not-an-object\"",
        );
        let bad_status = base.replace("updated_at = 10", "updated_at = 10\nstatus = \"no\"");

        // ACT
        let unknown_error = parse_snapshot_value(&unknown).unwrap_err();
        let missing_error = parse_snapshot_value(&missing).unwrap_err();
        let uid_error = parse_snapshot_value(&bad_uid).unwrap_err();
        let finalizers_error = parse_snapshot_value(&bad_finalizers).unwrap_err();
        let deletion_error = parse_snapshot_value(&bad_deletion).unwrap_err();
        let missing_spec_error = parse_snapshot_value(&missing_spec).unwrap_err();
        let spec_error = parse_snapshot_value(&bad_spec).unwrap_err();
        let status_error = parse_snapshot_value(&bad_status).unwrap_err();

        // ASSERT
        assert_eq!(unknown_error.context, "resource[0].extra");
        assert_eq!(unknown_error.message, "unknown field");
        assert_eq!(missing_error.context, "resource[0].uid");
        assert_eq!(missing_error.message, "missing field");
        assert_eq!(uid_error.context, "resource[0].uid");
        assert!(uid_error.message.contains("non-negative"));
        assert_eq!(finalizers_error.context, "resource[0].finalizers[0]");
        assert_eq!(finalizers_error.message, "expected a string");
        assert_eq!(deletion_error.context, "resource[0].deletion_timestamp");
        assert!(deletion_error.message.contains("non-negative"));
        assert_eq!(missing_spec_error.context, "resource[0].spec");
        assert_eq!(missing_spec_error.message, "missing field");
        assert_eq!(spec_error.context, "resource[0].spec");
        assert_eq!(spec_error.message, "expected an object");
        assert_eq!(status_error.context, "resource[0].status");
        assert_eq!(status_error.message, "expected an object");
    }

    #[test]
    fn rejects_metadata_invariant_violations() {
        // ARRANGE
        let zero_generation = BASE_RESOURCE.replace("generation = 1", "generation = 0");
        let observed_ahead =
            BASE_RESOURCE.replace("observed_generation = 0", "observed_generation = 2");
        let version_ahead = BASE_RESOURCE.replace(
            "resource_version = 1\nobserved_generation",
            "resource_version = 2\nobserved_generation",
        );
        let deleting_without_finalizer =
            BASE_RESOURCE.replace("updated_at = 10", "updated_at = 10\ndeletion_timestamp = 5");
        let duplicate_uid = r#"
api_version = "muak.dev/v1"
resource_version = 1
next_uid = 3

[[resource]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
name = "one"
uid = 1
generation = 1
resource_version = 1
observed_generation = 0
finalizers = []
created_at = 10
updated_at = 10

[resource.spec]
type = "dummy"

[[resource]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
name = "two"
uid = 1
generation = 1
resource_version = 1
observed_generation = 0
finalizers = []
created_at = 10
updated_at = 10

[resource.spec]
type = "dummy"
"#;
        let stale_next_uid = BASE_RESOURCE.replace("next_uid = 2", "next_uid = 1");

        // ACT
        let generation_error = parse_snapshot_value(&zero_generation).unwrap_err();
        let observed_error = parse_snapshot_value(&observed_ahead).unwrap_err();
        let version_error = parse_snapshot_value(&version_ahead).unwrap_err();
        let deletion_error = parse_snapshot_value(&deleting_without_finalizer).unwrap_err();
        let uid_error = parse_snapshot_value(duplicate_uid).unwrap_err();
        let next_uid_error = parse_snapshot_value(&stale_next_uid).unwrap_err();

        // ASSERT
        assert_eq!(generation_error.context, "resource[0].generation");
        assert_eq!(generation_error.message, "must be at least 1");
        assert_eq!(observed_error.context, "resource[0].observed_generation");
        assert!(
            observed_error
                .message
                .contains("must not exceed generation")
        );
        assert_eq!(version_error.context, "resource[0].resource_version");
        assert!(
            version_error
                .message
                .contains("must not exceed snapshot resource_version")
        );
        assert_eq!(deletion_error.context, "resource[0].deletion_timestamp");
        assert!(deletion_error.message.contains("finalizers are empty"));
        assert_eq!(uid_error.context, "resource[1].uid");
        assert!(uid_error.message.contains("duplicate uid"));
        assert_eq!(next_uid_error.context, "next_uid");
        assert!(next_uid_error.message.contains("maximum resource uid"));
    }

    #[test]
    fn rejects_non_array_resources_and_null_optional_values() {
        // ARRANGE
        let source =
            "api_version = \"muak.dev/v1\"\nresource_version = 1\nnext_uid = 1\nresource = 1\n";
        let null_resource = json!({
            "api_version": "muak.dev/v1",
            "resource_version": 1_i64,
            "next_uid": 1_i64,
            "resource": null,
        });
        let mut null_deletion = parse_snapshot_value(SNAPSHOT).unwrap();
        null_deletion["resource"][0]["deletion_timestamp"] = Value::Null;
        let mut null_status = parse_snapshot_value(SNAPSHOT).unwrap();
        null_status["resource"][0]["status"] = Value::Null;

        // ACT
        let error = parse_snapshot_value(source).unwrap_err();
        let encode_error = encode_snapshot_value(&Value::Null).unwrap_err();
        let resource_error = encode_snapshot_value(&null_resource).unwrap_err();
        let deletion_error = encode_snapshot_value(&null_deletion).unwrap_err();
        let status_error = encode_snapshot_value(&null_status).unwrap_err();

        // ASSERT
        assert_eq!(error.context, "resource");
        assert_eq!(error.message, "expected an array of tables");
        assert!(encode_error.message.contains("object"));
        assert_eq!(resource_error.context, "resource");
        assert_eq!(resource_error.message, "expected an array of tables");
        assert_eq!(deletion_error.context, "resource[0].deletion_timestamp");
        assert!(deletion_error.message.contains("non-negative integer"));
        assert_eq!(status_error.context, "resource[0].status");
        assert_eq!(status_error.message, "expected an object");
    }

    #[test]
    fn round_trips_nested_tables_arrays_and_conditions() {
        // ARRANGE
        let source = r#"
api_version = "muak.dev/v1"
resource_version = 4
next_uid = 2

[[resource]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
name = "nested"
uid = 1
generation = 1
resource_version = 4
observed_generation = 1
finalizers = ["muak.dev/link"]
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
    fn enforces_counter_range_and_i64_boundaries() {
        // ARRANGE
        let max = i64::MAX;
        let source = format!(
            r#"
api_version = "muak.dev/v1"
resource_version = {max}
next_uid = {max}

[[resource]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
name = "one"
uid = {}
generation = {max}
resource_version = {max}
observed_generation = {max}
deletion_timestamp = {max}
finalizers = ["muak.dev/link"]
created_at = {max}
updated_at = {max}

[resource.spec]
type = "dummy"
"#,
            max - 1
        );
        let mut overflow_version = parse_snapshot_value(&source).unwrap();
        overflow_version["resource_version"] = Value::Number(Number::from(u64::MAX));
        let mut overflow_entry = parse_snapshot_value(&source).unwrap();
        overflow_entry["resource"][0]["created_at"] = Value::Number(Number::from(u64::MAX));
        let zero = "api_version = \"muak.dev/v1\"\nresource_version = 0\nnext_uid = 0\n";

        // ACT
        let parsed = parse_snapshot_value(&source).unwrap();
        let encoded = encode_snapshot_value(&parsed).unwrap();
        let reparsed = parse_snapshot_value(&encoded).unwrap();
        let version_error = encode_snapshot_value(&overflow_version).unwrap_err();
        let entry_error = encode_snapshot_value(&overflow_entry).unwrap_err();
        let zero_value = parse_snapshot_value(zero).unwrap();

        // ASSERT
        assert_eq!(
            parsed.get("resource_version").and_then(Value::as_i64),
            Some(max)
        );
        let entry = &parsed.get("resource").and_then(Value::as_array).unwrap()[0];
        assert_eq!(entry.get("uid").and_then(Value::as_i64), Some(max - 1));
        assert_eq!(entry.get("created_at").and_then(Value::as_i64), Some(max));
        assert_eq!(reparsed, parsed);
        assert_eq!(version_error.context, "resource_version");
        assert!(version_error.message.contains("exceeds"));
        assert!(version_error.message.contains("TOML integer range"));
        assert_eq!(entry_error.context, "resource[0].created_at");
        assert!(entry_error.message.contains("exceeds"));
        assert!(entry_error.message.contains("TOML integer range"));
        assert_eq!(
            zero_value.get("resource_version").and_then(Value::as_i64),
            Some(0)
        );
    }

    #[test]
    fn rejects_invalid_identity_name_and_finalizer_metadata() {
        // ARRANGE
        let base = BASE_RESOURCE;
        let empty_api = base.replace(
            "api_version = \"network.muak.dev/v1alpha1\"",
            "api_version = \"\"",
        );
        let empty_kind = base.replace("kind = \"Link\"", "kind = \"\"");
        let empty_name = base.replace("name = \"one\"", "name = \"\"");
        let long_name = base.replace("name = \"one\"", &format!("name = \"{}\"", "a".repeat(64)));
        let empty_finalizer = base.replace("finalizers = []", "finalizers = [\"\"]");
        let duplicate_finalizer = base.replace("finalizers = []", "finalizers = [\"a\", \"a\"]");
        let too_many_finalizers = base.replace(
            "finalizers = []",
            "finalizers = [\"a\", \"b\", \"c\", \"d\", \"e\", \"f\", \"g\", \"h\", \"i\"]",
        );

        // ACT
        let api_error = parse_snapshot_value(&empty_api).unwrap_err();
        let kind_error = parse_snapshot_value(&empty_kind).unwrap_err();
        let name_error = parse_snapshot_value(&empty_name).unwrap_err();
        let long_name_error = parse_snapshot_value(&long_name).unwrap_err();
        let empty_finalizer_error = parse_snapshot_value(&empty_finalizer).unwrap_err();
        let duplicate_error = parse_snapshot_value(&duplicate_finalizer).unwrap_err();
        let too_many_error = parse_snapshot_value(&too_many_finalizers).unwrap_err();

        // ASSERT
        assert_eq!(api_error.context, "resource[0].api_version");
        assert_eq!(api_error.message, "must be a non-empty string");
        assert_eq!(kind_error.context, "resource[0].kind");
        assert_eq!(kind_error.message, "must be a non-empty string");
        assert_eq!(name_error.context, "resource[0].name");
        assert_eq!(name_error.message, "must be a non-empty string");
        assert_eq!(long_name_error.context, "resource[0].name");
        assert!(long_name_error.message.contains("too long"));
        assert_eq!(empty_finalizer_error.context, "resource[0].finalizers[0]");
        assert_eq!(empty_finalizer_error.message, "must be a non-empty string");
        assert_eq!(duplicate_error.context, "resource[0].finalizers[1]");
        assert!(duplicate_error.message.contains("duplicate finalizer"));
        assert_eq!(too_many_error.context, "resource[0].finalizers");
        assert!(too_many_error.message.contains("at most 8"));
    }

    #[test]
    fn accepts_name_length_boundary_and_max_finalizers() {
        // ARRANGE
        let name = "a".repeat(63);
        let source = format!(
            r#"
api_version = "muak.dev/v1"
resource_version = 1
next_uid = 2

[[resource]]
api_version = "network.muak.dev/v1alpha1"
kind = "Link"
name = "{name}"
uid = 1
generation = 1
resource_version = 1
observed_generation = 0
finalizers = ["a", "b", "c", "d", "e", "f", "g", "h"]
created_at = 10
updated_at = 10

[resource.spec]
type = "dummy"
"#
        );

        // ACT
        let value = parse_snapshot_value(&source).unwrap();
        let encoded = encode_snapshot_value(&value).unwrap();
        let reparsed = parse_snapshot_value(&encoded).unwrap();

        // ASSERT
        assert_eq!(reparsed, value);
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
