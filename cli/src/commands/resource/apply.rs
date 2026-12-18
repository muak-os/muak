use std::path::Path;

use anyhow::{Context as _, Result, anyhow};
use reconcile_api_unix::client::Client;
use serde_json::Value;
use tui::console::Console;

use super::error;

const CHANGE_VERBS: [&str; 3] = ["created", "updated", "deleted"];

/// Sends a resources TOML file to the daemon and prints one line per change.
///
/// # Errors
///
/// Returns file, transport, API or response parsing errors.
pub(crate) async fn handle(client: &mut Client, file: &Path, console: &Console) -> Result<()> {
    let bytes =
        std::fs::read(file).with_context(|| format!("failed to read {}", file.display()))?;
    let response = client
        .request_with_content_type("POST", "/apply", Some("application/toml"), Some(&bytes))
        .await?;
    let value = error::success_json(&response)?;

    print_changes(&value, console)
}

fn print_changes(value: &Value, console: &Console) -> Result<()> {
    for line in change_lines(value)? {
        console.success(&line)?;
    }

    Ok(())
}

fn change_lines(value: &Value) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    for verb in CHANGE_VERBS {
        let entries = value
            .get(verb)
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow!("invalid apply response: '{verb}' must be an array"))?;
        for entry in entries {
            let kind = entry
                .get("kind")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("invalid apply response: missing kind"))?;
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("invalid apply response: missing name"))?;
            lines.push(format!("{verb} {kind}/{name}"));
        }
    }

    Ok(lines)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::change_lines;

    #[test]
    fn change_lines_keep_response_order_and_skip_empty_changes() {
        // ARRANGE
        let response = json!({
            "created": [
                { "api_version": "muak.dev/v1", "kind": "Link", "name": "a" },
                { "api_version": "muak.dev/v1", "kind": "Link", "name": "b" },
            ],
            "updated": [{ "api_version": "muak.dev/v1", "kind": "Address", "name": "c" }],
            "deleted": [{ "api_version": "muak.dev/v1", "kind": "Link", "name": "d" }],
            "resource_version": 4_u64,
        });
        let empty = json!({ "created": [], "updated": [], "deleted": [] });

        // ACT
        let lines = change_lines(&response).unwrap();
        let empty_lines = change_lines(&empty).unwrap();

        // ASSERT
        assert_eq!(
            lines,
            [
                "created Link/a",
                "created Link/b",
                "updated Address/c",
                "deleted Link/d",
            ]
        );
        assert_eq!(empty_lines, Vec::<String>::new());
    }

    #[test]
    fn rejects_missing_or_non_array_change_lists() {
        // ARRANGE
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
            .map(|case| change_lines(&case.0).unwrap_err().to_string())
            .collect::<Vec<_>>();

        // ASSERT
        for (case, error) in cases.iter().zip(errors.iter()) {
            assert!(error.contains("invalid apply response"), "{error}");
            assert!(error.contains(case.1), "{error}");
        }
    }

    #[test]
    fn rejects_entries_missing_kind_or_name() {
        // ARRANGE
        let missing_kind = json!({
            "created": [{ "api_version": "muak.dev/v1", "name": "a" }],
            "updated": [],
            "deleted": [],
        });
        let missing_name = json!({
            "created": [],
            "updated": [{ "api_version": "muak.dev/v1", "kind": "Link" }],
            "deleted": [],
        });

        // ACT
        let kind_error = change_lines(&missing_kind).unwrap_err().to_string();
        let name_error = change_lines(&missing_name).unwrap_err().to_string();

        // ASSERT
        assert!(kind_error.contains("missing kind"), "{kind_error}");
        assert!(name_error.contains("missing name"), "{name_error}");
    }
}
