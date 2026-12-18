use serde_json::Value;
use tui::table::Table;

use super::catalog::KindInfo;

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

/// Formats a JSON column or metadata value for plain table output.
pub(crate) fn column_value(value: &Value) -> String {
    match *value {
        Value::Bool(flag) => flag.to_string(),
        Value::Number(ref number) => number.to_string(),
        Value::String(ref text) => text.clone(),
        Value::Null => String::from("-"),
        Value::Array(_) | Value::Object(_) => value.to_string(),
    }
}

/// Formats one named field of a resource object, falling back to `-`.
pub(crate) fn field_text(value: &Value, field: &str) -> String {
    value
        .get(field)
        .map_or_else(|| String::from("-"), column_value)
}

/// Builds the resource table with `NAME` plus catalog print column headers and values.
pub(crate) fn resources_table(kind: &KindInfo, items: &[Value]) -> Table {
    let headers = resource_headers(kind);
    let header_refs = refs(&headers);
    let mut table = Table::new().header(&header_refs);
    for item in items {
        let cells = resource_cells(kind, item);
        let cell_refs = refs(&cells);
        table = table.row(&cell_refs);
    }

    table
}

/// Builds a two-column `FIELD`/`VALUE` table from metadata rows.
pub(crate) fn fields_table(rows: &[(&str, String)]) -> Table {
    let mut table = Table::new().header(&["FIELD", "VALUE"]);
    for &(field, ref value) in rows {
        table = table.row(&[field, value.as_str()]);
    }

    table
}

/// Builds the conditions table in the fixed condition column order.
pub(crate) fn conditions_table(conditions: &[Value]) -> Table {
    let mut table = Table::new().header(&CONDITION_COLUMNS);
    for condition in conditions {
        let cells = CONDITION_FIELDS
            .iter()
            .map(|field| field_text(condition, field))
            .collect::<Vec<_>>();
        let cell_refs = refs(&cells);
        table = table.row(&cell_refs);
    }

    table
}

fn resource_headers(kind: &KindInfo) -> Vec<String> {
    let mut headers = Vec::with_capacity(kind.print_columns.len().saturating_add(1));
    headers.push(String::from("NAME"));
    for column in &kind.print_columns {
        headers.push(column.to_ascii_uppercase());
    }

    headers
}

fn resource_cells(kind: &KindInfo, item: &Value) -> Vec<String> {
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

fn refs(cells: &[String]) -> Vec<&str> {
    let mut refs = Vec::with_capacity(cells.len());
    refs.extend(cells.iter().map(String::as_str));

    refs
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tui::screen::ansi::Ansi;
    use tui::size::Size;
    use tui::style::Theme;
    use tui::table::Table;

    use super::{column_value, conditions_table, fields_table, resources_table};
    use crate::commands::resource::catalog::Catalog;

    fn rendered(table: &Table) -> String {
        let mut screen = Ansi::new(Vec::new(), Size::default());
        table.render(&mut screen, Theme::plain()).unwrap();

        String::from_utf8(screen.into_inner()).unwrap()
    }

    fn catalog() -> Catalog {
        Catalog::from_json(&json!({
            "kinds": [{
                "api_version": "muak.dev/v1",
                "kind": "Link",
                "plural": "links",
                "singular": "link",
                "short_names": ["ln"],
                "status": true,
                "conditions": true,
                "print_columns": ["Ready", "Admin"],
            }],
        }))
        .unwrap()
    }

    #[test]
    fn column_value_formats_scalars_and_null() {
        // ARRANGE
        let values = [
            json!(true),
            json!(false),
            json!(1500_u32),
            json!("dummy"),
            json!(null),
        ];

        // ACT
        let rendered = values.iter().map(column_value).collect::<Vec<_>>();

        // ASSERT
        assert_eq!(rendered, ["true", "false", "1500", "dummy", "-"]);
    }

    #[test]
    fn resources_table_uses_uppercase_headers_and_column_values() {
        // ARRANGE
        let catalog = catalog();
        let kind = catalog.resolve("links").unwrap();
        let items = [json!({
            "name": "muak-dummy0",
            "columns": [
                { "name": "Ready", "value": true },
                { "name": "Admin", "value": false },
            ],
        })];

        // ACT
        let output = rendered(&resources_table(kind, &items));

        // ASSERT
        assert!(output.contains("NAME"));
        assert!(output.contains("READY"));
        assert!(output.contains("ADMIN"));
        assert!(output.contains("muak-dummy0"));
        assert!(output.contains("true"));
        assert!(output.contains("false"));
    }

    #[test]
    fn resources_table_matches_columns_by_name_then_index() {
        // ARRANGE
        let catalog = catalog();
        let kind = catalog.resolve("links").unwrap();
        let items = [json!({
            "name": "muak-dummy0",
            "columns": [
                { "name": "Admin", "value": false },
                { "name": "Ready", "value": true },
            ],
        })];

        // ACT
        let output = rendered(&resources_table(kind, &items));

        // ASSERT
        let row = output
            .lines()
            .find(|line| line.contains("muak-dummy0"))
            .expect("row for muak-dummy0");
        let cells = row.split_whitespace().collect::<Vec<_>>();
        assert_eq!(cells, ["muak-dummy0", "true", "false"]);
    }

    #[test]
    fn fields_table_lists_rows() {
        // ARRANGE
        let rows = [("NAME", String::from("muak-dummy0"))];

        // ACT
        let output = rendered(&fields_table(&rows));

        // ASSERT
        assert!(output.contains("FIELD"));
        assert!(output.contains("VALUE"));
        assert!(output.contains("NAME"));
        assert!(output.contains("muak-dummy0"));
    }

    #[test]
    fn conditions_table_lists_condition_fields() {
        // ARRANGE
        let conditions = [json!({
            "type": "Ready",
            "status": "True",
            "reason": "Ready",
            "message": "link is ready",
            "observed_generation": 1_u64,
            "last_transition_time": 7_u64,
        })];

        // ACT
        let output = rendered(&conditions_table(&conditions));

        // ASSERT
        assert!(output.contains("TYPE"));
        assert!(output.contains("OBSERVED_GENERATION"));
        assert!(output.contains("LAST_TRANSITION_TIME"));
        assert!(output.contains("Ready"));
        assert!(output.contains("True"));
        assert!(output.contains("link is ready"));
    }
}
