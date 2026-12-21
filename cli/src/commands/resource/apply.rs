use anyhow::{Context as _, Result};
use api_http::client::reconcile;
use tui::console::Console;

use super::REQUEST_TIMEOUT;
use crate::client::connection::Connection;

/// Sends resources TOML bytes to the daemon and prints one line per change.
///
/// # Errors
///
/// Returns transport or response formatting errors.
pub(crate) async fn handle(
    connection: &mut Connection,
    body: &[u8],
    console: &Console,
) -> Result<()> {
    let client = connection.connect().await?;
    let response = reconcile::apply(client, body, REQUEST_TIMEOUT).await?;

    print_changes("created", &response, "created", console)?;
    print_changes("updated", &response, "updated", console)?;
    print_changes("deleted", &response, "deleted", console)?;

    Ok(())
}

fn print_changes(
    verb: &str,
    response: &serde_json::Value,
    field: &str,
    console: &Console,
) -> Result<()> {
    for key in response_keys(response, field)? {
        console.success(&format!("{verb} {}/{}", key.0, key.1))?;
    }

    Ok(())
}

fn response_keys<'a>(
    response: &'a serde_json::Value,
    field: &str,
) -> Result<Vec<(&'a str, &'a str)>> {
    let entries = response
        .get(field)
        .and_then(serde_json::Value::as_array)
        .with_context(|| format!("apply response missing '{field}' list"))?;

    entries
        .iter()
        .map(|entry| {
            let kind = entry
                .get("kind")
                .and_then(serde_json::Value::as_str)
                .with_context(|| format!("apply response '{field}' entry missing kind"))?;
            let name = entry
                .get("name")
                .and_then(serde_json::Value::as_str)
                .with_context(|| format!("apply response '{field}' entry missing name"))?;

            Ok((kind, name))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::response_keys;

    #[test]
    fn response_keys_preserve_response_order() {
        // ARRANGE
        let response = json!({
            "created": [
                {"api_version": "v1", "kind": "Link", "name": "a"},
                {"api_version": "v1", "kind": "Link", "name": "b"},
            ],
            "updated": [],
            "deleted": [],
        });

        // ACT
        let keys = response_keys(&response, "created").unwrap();

        // ASSERT
        assert_eq!(keys, vec![("Link", "a"), ("Link", "b")]);
    }

    #[test]
    fn response_keys_reject_missing_lists_and_fields() {
        // ARRANGE
        let missing_list = json!({});
        let missing_name = json!({"created": [{"kind": "Link"}]});

        // ACT
        let list_error = response_keys(&missing_list, "created").unwrap_err();
        let name_error = response_keys(&missing_name, "created").unwrap_err();

        // ASSERT
        assert!(list_error.to_string().contains("missing 'created' list"));
        assert!(name_error.to_string().contains("missing name"));
    }
}
