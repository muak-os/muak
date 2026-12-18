//! Display-neutral resource tables and details for the reconcile API.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod format;

use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::object::Resource;
use serde_json::Value;

use crate::format::{column_value, field_text};

const CONDITION_FIELDS: [&str; 6] = [
    "type",
    "status",
    "reason",
    "message",
    "observed_generation",
    "last_transition_time",
];
const CONDITION_COLUMNS: [&str; 6] = [
    "TYPE",
    "STATUS",
    "REASON",
    "MESSAGE",
    "OBSERVED_GENERATION",
    "LAST_TRANSITION_TIME",
];

/// Display-neutral table with header and row cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    /// Column headers in display order.
    pub headers: Vec<String>,
    /// Row cells in display order.
    pub rows: Vec<Vec<String>>,
}

/// Builds the resource table with `NAME` plus catalog print column headers and values.
#[must_use = "returns the rendered resource table"]
pub fn resources(kind: &ResolvedKind, resources: &[Resource]) -> Table {
    let headers = resource_headers(kind);
    let rows = resources
        .iter()
        .map(|resource| resource_cells(kind, resource.value()))
        .collect();

    Table { headers, rows }
}

/// Builds a two-column `FIELD`/`VALUE` table from metadata rows.
#[must_use = "returns the rendered field table"]
pub fn fields(rows: &[(String, String)]) -> Table {
    let headers = vec![String::from("FIELD"), String::from("VALUE")];
    let rows = rows
        .iter()
        .map(|row| vec![row.0.clone(), row.1.clone()])
        .collect();

    Table { headers, rows }
}

/// Builds the conditions table in the fixed condition column order.
#[must_use = "returns the rendered conditions table"]
pub fn conditions(conditions: &[Value]) -> Table {
    let headers = CONDITION_COLUMNS
        .iter()
        .map(|column| (*column).to_owned())
        .collect();
    let rows = conditions
        .iter()
        .map(|condition| {
            CONDITION_FIELDS
                .iter()
                .map(|field| field_text(condition, field))
                .collect()
        })
        .collect();

    Table { headers, rows }
}

/// Returns the resource metadata rows in describe order.
#[must_use = "returns the rendered metadata rows"]
pub fn metadata(resource: &Resource) -> Vec<(String, String)> {
    let value = resource.value();
    let mut rows = vec![
        (String::from("NAME"), field_text(value, "name")),
        (String::from("KIND"), field_text(value, "kind")),
        (
            String::from("API_VERSION"),
            field_text(value, "api_version"),
        ),
        (String::from("UID"), field_text(value, "uid")),
        (String::from("GENERATION"), field_text(value, "generation")),
        (
            String::from("RESOURCE_VERSION"),
            field_text(value, "resource_version"),
        ),
        (
            String::from("OBSERVED_GENERATION"),
            field_text(value, "observed_generation"),
        ),
        (String::from("CREATED_AT"), field_text(value, "created_at")),
        (String::from("UPDATED_AT"), field_text(value, "updated_at")),
    ];
    if value
        .get("deletion_timestamp")
        .is_some_and(|timestamp| !timestamp.is_null())
    {
        rows.push((
            String::from("DELETION_TIMESTAMP"),
            field_text(value, "deletion_timestamp"),
        ));
    }
    rows.push((String::from("FINALIZERS"), finalizers_text(value)));

    rows
}

/// Returns the status conditions slice when the kind supports conditions.
#[must_use = "returns the condition slice when available"]
pub fn condition_list<'a>(kind: &ResolvedKind, resource: &'a Resource) -> Option<&'a [Value]> {
    if !kind.conditions {
        return None;
    }

    resource
        .status()
        .and_then(|status| status.get("conditions"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
}

fn resource_headers(kind: &ResolvedKind) -> Vec<String> {
    let mut headers = Vec::with_capacity(kind.print_columns.len().saturating_add(1));
    headers.push(String::from("NAME"));
    for column in &kind.print_columns {
        headers.push(column.to_ascii_uppercase());
    }

    headers
}

fn resource_cells(kind: &ResolvedKind, item: &Value) -> Vec<String> {
    let mut cells = Vec::with_capacity(kind.print_columns.len().saturating_add(1));
    cells.push(field_text(item, "name"));
    for (index, column) in kind.print_columns.iter().enumerate() {
        cells.push(column_text(item, column, index));
    }

    cells
}

fn column_text(item: &Value, column: &str, index: usize) -> String {
    let Some(columns) = item.get("columns").and_then(Value::as_array) else {
        return String::from("-");
    };
    let entry = columns
        .iter()
        .find(|entry| entry.get("name").and_then(Value::as_str) == Some(column))
        .or_else(|| columns.get(index));

    entry.map_or_else(
        || String::from("-"),
        |entry| {
            entry
                .get("value")
                .map_or_else(|| String::from("-"), column_value)
        },
    )
}

fn finalizers_text(value: &Value) -> String {
    let joined = value
        .get("finalizers")
        .and_then(Value::as_array)
        .map_or_default(|finalizers| {
            finalizers
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        });

    if joined.is_empty() {
        String::from("-")
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use reconcile_client::catalog::{Cardinality, ResolvedKind};
    use reconcile_client::wire::object::Resource;
    use serde_json::{Value, json};

    use super::{condition_list, conditions, fields, metadata, resources};

    fn kind(conditions: bool) -> ResolvedKind {
        ResolvedKind {
            api_version: String::from("example.test/v1"),
            kind: String::from("Link"),
            plural: String::from("links"),
            singular: String::from("link"),
            short_names: vec![String::from("ln")],
            status: true,
            conditions,
            cardinality: Cardinality::Many,
            print_columns: vec![String::from("Ready"), String::from("Admin")],
        }
    }

    fn resource(value: Value) -> Resource {
        Resource::parse(value).unwrap()
    }

    #[test]
    fn resources_use_uppercase_headers_and_column_values() {
        // ARRANGE
        let kind = kind(true);
        let resource = resource(json!({
            "api_version": "example.test/v1",
            "kind": "Link",
            "name": "test-dummy0",
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 1_u64,
            "observed_generation": 1_u64,
            "finalizers": [],
            "spec": {},
            "columns": [
                { "name": "Ready", "value": true },
                { "name": "Admin", "value": false },
            ],
        }));

        // ACT
        let table = resources(&kind, &[resource]);

        // ASSERT
        assert_eq!(table.headers, ["NAME", "READY", "ADMIN"]);
        assert_eq!(table.rows, [["test-dummy0", "true", "false"]]);
    }

    #[test]
    fn resources_match_columns_by_name_then_index() {
        // ARRANGE
        let kind = kind(true);
        let resource = resource(json!({
            "api_version": "example.test/v1",
            "kind": "Link",
            "name": "test-dummy0",
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 1_u64,
            "observed_generation": 1_u64,
            "finalizers": [],
            "spec": {},
            "columns": [
                { "name": "Admin", "value": false },
                { "name": "Ready", "value": true },
            ],
        }));

        // ACT
        let table = resources(&kind, &[resource]);

        // ASSERT
        assert_eq!(table.rows, [["test-dummy0", "true", "false"]]);
    }

    #[test]
    fn resources_fall_back_to_column_index() {
        // ARRANGE
        let kind = kind(true);
        let resource = resource(json!({
            "api_version": "example.test/v1",
            "kind": "Link",
            "name": "test-dummy0",
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 1_u64,
            "observed_generation": 1_u64,
            "finalizers": [],
            "spec": {},
            "columns": [
                { "name": "Other", "value": "first" },
                { "name": "Another", "value": 2_u64 },
            ],
        }));

        // ACT
        let table = resources(&kind, &[resource]);

        // ASSERT
        assert_eq!(table.rows, [["test-dummy0", "first", "2"]]);
    }

    #[test]
    fn resources_format_null_arrays_and_objects_as_json() {
        // ARRANGE
        let kind = kind(true);
        let resource = resource(json!({
            "api_version": "example.test/v1",
            "kind": "Link",
            "name": "test-dummy0",
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 1_u64,
            "observed_generation": 1_u64,
            "finalizers": [],
            "spec": {},
            "columns": [
                { "name": "Ready", "value": null },
                { "name": "Admin", "value": ["a", 1_u64] },
            ],
        }));

        // ACT
        let table = resources(&kind, &[resource]);

        // ASSERT
        assert_eq!(table.rows, [["test-dummy0", "-", "[\"a\",1]"]]);
    }

    #[test]
    fn resources_format_missing_columns_as_dash() {
        // ARRANGE
        let kind = kind(true);
        let resource = resource(json!({
            "api_version": "example.test/v1",
            "kind": "Link",
            "name": "test-dummy0",
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 1_u64,
            "observed_generation": 1_u64,
            "finalizers": [],
            "spec": {},
        }));

        // ACT
        let table = resources(&kind, &[resource]);

        // ASSERT
        assert_eq!(table.rows, [["test-dummy0", "-", "-"]]);
    }

    #[test]
    fn fields_list_rows() {
        // ARRANGE
        let rows = [(String::from("NAME"), String::from("test-dummy0"))];

        // ACT
        let table = fields(&rows);

        // ASSERT
        assert_eq!(table.headers, ["FIELD", "VALUE"]);
        assert_eq!(table.rows, [["NAME", "test-dummy0"]]);
    }

    #[test]
    fn conditions_list_condition_fields() {
        // ARRANGE
        let items = [json!({
            "type": "Ready",
            "status": "True",
            "reason": "Ready",
            "message": "link is ready",
            "observed_generation": 1_u64,
            "last_transition_time": 7_u64,
        })];

        // ACT
        let table = conditions(&items);

        // ASSERT
        assert_eq!(
            table.headers,
            [
                "TYPE",
                "STATUS",
                "REASON",
                "MESSAGE",
                "OBSERVED_GENERATION",
                "LAST_TRANSITION_TIME",
            ]
        );
        assert_eq!(
            table.rows,
            [["Ready", "True", "Ready", "link is ready", "1", "7"]]
        );
    }

    #[test]
    fn conditions_fill_missing_fields_with_dash() {
        // ARRANGE
        let items = [json!({
            "type": "Ready",
            "status": null,
        })];

        // ACT
        let table = conditions(&items);

        // ASSERT
        assert_eq!(table.rows, [["Ready", "-", "-", "-", "-", "-"]]);
    }

    #[test]
    fn metadata_include_core_fields_and_optional_deletion_timestamp() {
        // ARRANGE
        let active = resource(json!({
            "api_version": "example.test/v1",
            "kind": "Link",
            "name": "test-dummy0",
            "uid": 7_u64,
            "generation": 1_u64,
            "resource_version": 2_u64,
            "observed_generation": 1_u64,
            "created_at": 10_u64,
            "updated_at": 11_u64,
            "deletion_timestamp": null,
            "finalizers": ["example.test/link"],
            "spec": {},
        }));
        let deleting = resource(json!({
            "api_version": "example.test/v1",
            "kind": "Link",
            "name": "test-dummy0",
            "uid": 7_u64,
            "generation": 1_u64,
            "resource_version": 2_u64,
            "observed_generation": 1_u64,
            "created_at": 10_u64,
            "updated_at": 11_u64,
            "deletion_timestamp": 12_u64,
            "finalizers": [],
            "spec": {},
        }));

        // ACT
        let active_rows = metadata(&active);
        let deleting_rows = metadata(&deleting);

        // ASSERT
        assert_eq!(
            active_rows[0],
            (String::from("NAME"), String::from("test-dummy0"))
        );
        assert!(active_rows.iter().all(|row| row.0 != "DELETION_TIMESTAMP"));
        assert_eq!(
            active_rows.last(),
            Some(&(
                String::from("FINALIZERS"),
                String::from("example.test/link")
            ))
        );
        assert!(
            deleting_rows
                .iter()
                .any(|row| row.0 == "DELETION_TIMESTAMP" && row.1 == "12")
        );
        assert_eq!(
            deleting_rows.last(),
            Some(&(String::from("FINALIZERS"), String::from("-")))
        );
    }

    #[test]
    fn metadata_join_multiple_finalizers() {
        // ARRANGE
        let resource = resource(json!({
            "api_version": "example.test/v1",
            "kind": "Link",
            "name": "test-dummy0",
            "uid": 7_u64,
            "generation": 1_u64,
            "resource_version": 2_u64,
            "observed_generation": 1_u64,
            "finalizers": ["example.test/link", "example.test/extra"],
            "spec": {},
        }));

        // ACT
        let rows = metadata(&resource);

        // ASSERT
        assert_eq!(
            rows.last(),
            Some(&(
                String::from("FINALIZERS"),
                String::from("example.test/link, example.test/extra")
            ))
        );
    }

    #[test]
    fn conditions_are_only_read_for_condition_capable_kinds() {
        // ARRANGE
        let with_status = resource(json!({
            "api_version": "example.test/v1",
            "kind": "Link",
            "name": "test-dummy0",
            "uid": 7_u64,
            "generation": 1_u64,
            "resource_version": 2_u64,
            "observed_generation": 1_u64,
            "finalizers": [],
            "spec": {},
            "status": {
                "conditions": [{ "type": "Ready", "status": "True" }],
            },
        }));
        let without_status = resource(json!({
            "api_version": "example.test/v1",
            "kind": "Link",
            "name": "test-dummy0",
            "uid": 7_u64,
            "generation": 1_u64,
            "resource_version": 2_u64,
            "observed_generation": 1_u64,
            "finalizers": [],
            "spec": {},
        }));

        // ACT
        let capable = condition_list(&kind(true), &with_status);
        let not_capable = condition_list(&kind(false), &with_status);
        let missing = condition_list(&kind(true), &without_status);

        // ASSERT
        assert_eq!(capable.map(<[Value]>::len), Some(1));
        assert!(not_capable.is_none());
        assert!(missing.is_none());
    }
}
