use std::path::Path;

use anyhow::{Context as _, Result, bail};
use reconcile_api_unix::client::Client;
use serde_json::{Map, Value, json};
use tui::console::Console;

use super::catalog::Catalog;
use super::error;

const MAX_NAME_LEN: usize = 63;
const CHANGE_VERBS: [&str; 3] = ["created", "updated", "deleted"];

/// Applies a resources TOML file through the daemon and prints one line per change.
///
/// # Errors
///
/// Returns file, catalog, TOML conversion, transport or API errors.
pub(crate) async fn handle(client: &mut Client, file: &Path, console: &Console) -> Result<()> {
    let catalog = Catalog::fetch(client).await?;
    let source = std::fs::read_to_string(file)
        .with_context(|| format!("failed to read {}", file.display()))?;
    let documents = documents(&source, &catalog)?;
    let body = serde_json::to_vec(&Value::Array(documents))?;
    let response = client.request("POST", "/apply", Some(&body)).await?;
    let value = error::success_json(&response)?;

    print_changes(&value, console)
}

fn print_changes(value: &Value, console: &Console) -> Result<()> {
    for verb in CHANGE_VERBS {
        let entries = value
            .get(verb)
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow::anyhow!("invalid apply response: '{verb}' must be an array"))?;
        for entry in entries {
            let kind = entry
                .get("kind")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("invalid apply response: missing kind"))?;
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("invalid apply response: missing name"))?;
            console.success(&format!("{verb} {kind}/{name}"))?;
        }
    }

    Ok(())
}

fn documents(source: &str, catalog: &Catalog) -> Result<Vec<Value>> {
    let table: toml::Table = toml::from_str(source)
        .map_err(|error| anyhow::anyhow!("failed to parse resources: {error}"))?;
    let api_version = api_version(&table)?;
    let mut entries = table
        .iter()
        .filter(|&(key, _value)| key.as_str() != "api_version")
        .map(|(key, value)| (key.as_str(), value))
        .collect::<Vec<_>>();
    entries.sort_by(|left, right| left.0.cmp(right.0));

    let mut documents = Vec::new();
    for (key, value) in entries {
        match *value {
            toml::Value::Table(ref entry) => {
                documents.push(convert_entry(key, entry, api_version, catalog)?);
            }
            toml::Value::Array(ref entries) => {
                append_array(key, entries, api_version, catalog, &mut documents)?;
            }
            toml::Value::String(_)
            | toml::Value::Integer(_)
            | toml::Value::Float(_)
            | toml::Value::Boolean(_)
            | toml::Value::Datetime(_) => {
                bail!("table {key} must be a table or an array of tables");
            }
        }
    }

    Ok(documents)
}

fn api_version(table: &toml::Table) -> Result<&str> {
    let Some(value) = table.get("api_version") else {
        bail!("missing api_version");
    };

    value
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("api_version must be a string"))
}

fn entry_table<'a>(key: &str, value: &'a toml::Value) -> Result<&'a toml::Table> {
    let toml::Value::Table(ref table) = *value else {
        bail!("table {key} must contain tables");
    };

    Ok(table)
}

fn append_array(
    key: &str,
    entries: &[toml::Value],
    api_version: &str,
    catalog: &Catalog,
    documents: &mut Vec<Value>,
) -> Result<()> {
    for entry in entries {
        let table = entry_table(key, entry)?;
        documents.push(convert_entry(key, table, api_version, catalog)?);
    }

    Ok(())
}

fn convert_entry(
    key: &str,
    entry: &toml::Table,
    api_version: &str,
    catalog: &Catalog,
) -> Result<Value> {
    let kind = catalog
        .resolve(key)
        .map_err(|_error| anyhow::anyhow!("unknown table {key}"))?;
    if kind.api_version != api_version {
        bail!("unknown api_version '{api_version}' for table {key}");
    }
    let mut fields = entry.clone();
    let name = match fields.remove("name") {
        Some(toml::Value::String(name)) => name,
        Some(_) => bail!("table {key} name must be a string"),
        None => bail!("table {key} is missing name"),
    };
    validate_name(&name).with_context(|| format!("table {key} has invalid name '{name}'"))?;
    let spec =
        table_to_json(&fields).with_context(|| format!("table {key} has unsupported value"))?;

    Ok(json!({
        "api_version": kind.api_version,
        "kind": kind.kind,
        "name": name,
        "spec": spec,
    }))
}

fn validate_name(name: &str) -> Result<()> {
    if name.is_empty() {
        bail!("name is empty");
    }
    if name.len() > MAX_NAME_LEN {
        bail!("name is longer than {MAX_NAME_LEN} bytes");
    }

    Ok(())
}

fn table_to_json(table: &toml::Table) -> Result<Value> {
    let mut object = Map::new();
    for (key, value) in table {
        object.insert(key.clone(), value_to_json(value)?);
    }

    Ok(Value::Object(object))
}

fn value_to_json(value: &toml::Value) -> Result<Value> {
    match *value {
        toml::Value::String(ref text) => Ok(Value::String(text.clone())),
        toml::Value::Integer(number) => Ok(Value::from(number)),
        toml::Value::Float(number) => {
            let number = serde_json::Number::from_f64(number)
                .ok_or_else(|| anyhow::anyhow!("non-finite float"))?;

            Ok(Value::Number(number))
        }
        toml::Value::Boolean(flag) => Ok(Value::Bool(flag)),
        toml::Value::Array(ref items) => items
            .iter()
            .map(value_to_json)
            .collect::<Result<Vec<_>>>()
            .map(Value::Array),
        toml::Value::Table(ref table) => table_to_json(table),
        toml::Value::Datetime(_) => bail!("unsupported datetime value"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use toml::Table;
    use tui::console::Console;
    use tui::glyphs::Glyphs;
    use tui::output::{Mode, Output};
    use tui::size::Size;
    use tui::style::Theme;

    use super::{documents, print_changes, table_to_json};
    use crate::commands::resource::catalog::Catalog;

    fn catalog() -> Catalog {
        Catalog::from_json(&json!({
            "kinds": [
                {
                    "api_version": "muak.dev/v1",
                    "kind": "Link",
                    "plural": "links",
                    "singular": "link",
                    "short_names": ["ln"],
                    "print_columns": ["Ready", "Admin"],
                },
                {
                    "api_version": "muak.dev/v1",
                    "kind": "Address",
                    "plural": "addresses",
                    "singular": "address",
                    "short_names": ["addr"],
                    "print_columns": [],
                },
            ],
        }))
        .unwrap()
    }

    fn error_text(source: &str) -> String {
        let error = documents(source, &catalog()).unwrap_err();

        format!("{error:#}")
    }

    fn console() -> Console {
        let output = Output {
            mode: Mode::Plain,
            theme: Theme::plain(),
            glyphs: Glyphs::plain(),
            size: Size::new(80, 25),
            verbose: false,
        };

        Console::new(output, output)
    }

    #[test]
    fn converts_array_of_tables_to_documents() {
        // ARRANGE
        let source = "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"muak-dummy0\"\ntype = \"dummy\"\nup = true\nmtu = 1500\n";
        let expected: Value = serde_json::from_str(
            r#"[{"api_version":"muak.dev/v1","kind":"Link","name":"muak-dummy0","spec":{"type":"dummy","up":true,"mtu":1500}}]"#,
        )
        .unwrap();

        // ACT
        let converted = Value::Array(documents(source, &catalog()).unwrap());

        // ASSERT
        assert_eq!(converted, expected);
    }

    #[test]
    fn converts_single_table_to_document() {
        // ARRANGE
        let source = "api_version = \"muak.dev/v1\"\n\n[link]\nname = \"muak-dummy0\"\ntype = \"dummy\"\nup = false\n";

        // ACT
        let converted = documents(source, &catalog()).unwrap();

        // ASSERT
        assert_eq!(converted.len(), 1);
        assert_eq!(converted[0].get("name"), Some(&json!("muak-dummy0")));
        assert_eq!(
            converted[0].get("spec"),
            Some(&json!({"type": "dummy", "up": false}))
        );
    }

    #[test]
    fn sorts_top_level_tables_in_byte_order() {
        // ARRANGE
        let source = "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"b\"\ntype = \"dummy\"\n\n[[address]]\nname = \"a\"\n\n[[link]]\nname = \"a\"\ntype = \"dummy\"\n";

        // ACT
        let converted = documents(source, &catalog()).unwrap();
        let order = converted
            .iter()
            .map(|document| {
                format!(
                    "{}/{}",
                    document.get("kind").and_then(Value::as_str).unwrap(),
                    document.get("name").and_then(Value::as_str).unwrap()
                )
            })
            .collect::<Vec<_>>();

        // ASSERT
        assert_eq!(order, ["Address/a", "Link/b", "Link/a"]);
    }

    #[test]
    fn rejects_unknown_table() {
        // ARRANGE
        let source = "api_version = \"muak.dev/v1\"\n\n[[widget]]\nname = \"wan\"\n";

        // ACT
        let text = error_text(source);

        // ASSERT
        assert!(text.contains("unknown table"));
        assert!(text.contains("widget"));
    }

    #[test]
    fn rejects_unknown_api_version() {
        // ARRANGE
        let source = "api_version = \"muak.dev/v2\"\n\n[[link]]\nname = \"muak-dummy0\"\n";

        // ACT
        let text = error_text(source);

        // ASSERT
        assert!(text.contains("unknown api_version"));
        assert!(text.contains("muak.dev/v2"));
    }

    #[test]
    fn rejects_missing_api_version() {
        // ARRANGE
        let source = "[[link]]\nname = \"muak-dummy0\"\n";

        // ACT
        let text = error_text(source);

        // ASSERT
        assert!(text.contains("missing api_version"));
    }

    #[test]
    fn rejects_missing_and_non_string_name() {
        // ARRANGE
        let missing = "api_version = \"muak.dev/v1\"\n\n[[link]]\ntype = \"dummy\"\n";
        let wrong_type = "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = 5\ntype = \"dummy\"\n";

        // ACT
        let missing_text = error_text(missing);
        let wrong_text = error_text(wrong_type);

        // ASSERT
        assert!(missing_text.contains("missing name"));
        assert!(wrong_text.contains("name must be a string"));
    }

    #[test]
    fn rejects_empty_name() {
        // ARRANGE
        let source = "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"\"\n";

        // ACT
        let text = error_text(source);

        // ASSERT
        assert!(text.contains("invalid name"));
        assert!(text.contains("name is empty"));
    }

    #[test]
    fn converts_nested_arrays_tables_and_floats() {
        // ARRANGE
        let source = "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"muak-dummy0\"\ntype = \"dummy\"\ntags = [\"a\", \"b\"]\nrate = 1.5\n\n[link.meta]\nkey = \"value\"\n";

        // ACT
        let converted = documents(source, &catalog()).unwrap();

        // ASSERT
        assert_eq!(
            converted[0].get("spec"),
            Some(&json!({
                "type": "dummy",
                "tags": ["a", "b"],
                "rate": 1.5_f64,
                "meta": { "key": "value" },
            }))
        );
    }

    #[test]
    fn rejects_datetime_values() {
        // ARRANGE
        let source = "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"muak-dummy0\"\nwhen = 2020-01-01T00:00:00Z\n";

        // ACT
        let text = error_text(source);

        // ASSERT
        assert!(text.contains("unsupported datetime value"));
    }

    #[test]
    fn rejects_non_finite_floats() {
        // ARRANGE
        let nan_source = "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"muak-dummy0\"\ntype = \"dummy\"\nrate = nan\n";
        let inf_source = "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"muak-dummy0\"\ntype = \"dummy\"\nrate = inf\n";

        // ACT
        let nan_text = error_text(nan_source);
        let inf_text = error_text(inf_source);

        // ASSERT
        assert!(nan_text.contains("non-finite float"));
        assert!(inf_text.contains("non-finite float"));
    }

    #[test]
    fn rejects_name_longer_than_the_limit() {
        // ARRANGE
        let name = "a".repeat(super::MAX_NAME_LEN + 1);
        let source = format!(
            "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"{name}\"\ntype = \"dummy\"\n"
        );

        // ACT
        let text = error_text(&source);

        // ASSERT
        assert!(text.contains("invalid name"));
        assert!(text.contains("longer than 63 bytes"));
    }

    #[test]
    fn rejects_missing_or_non_array_change_lists() {
        // ARRANGE
        let console = console();
        let cases = [
            (json!({}), "created"),
            (json!({ "created": [], "updated": {} }), "updated"),
            (
                json!({ "created": [], "updated": [], "deleted": "none" }),
                "deleted",
            ),
        ];

        // ACT
        let errors = cases
            .iter()
            .map(|case| print_changes(&case.0, &console).unwrap_err().to_string())
            .collect::<Vec<_>>();

        // ASSERT
        for (case, error) in cases.iter().zip(errors.iter()) {
            assert!(error.contains("invalid apply response"), "{error}");
            assert!(error.contains(case.1), "{error}");
        }
    }

    #[test]
    fn table_conversion_preserves_nested_values() {
        // ARRANGE
        let table: Table = toml::from_str("name = \"x\"\nnested = { list = [1, 2] }").unwrap();

        // ACT
        let value = table_to_json(&table).unwrap();

        // ASSERT
        assert_eq!(
            value,
            json!({"name": "x", "nested": { "list": [1_u32, 2_u32] }})
        );
    }
}
