use anyhow::{Context as _, Result};
use api_http::client::reconcile;
use serde_json::Value;
use tui::console::Console;

use super::{REQUEST_TIMEOUT, resolve};
use crate::client::connection::Connection;

#[derive(Debug)]
struct Key<'a> {
    kind: &'a str,
    name: &'a str,
}

/// Deletes one resource and prints its deleted identity.
///
/// # Errors
///
/// Returns catalog resolution, transport or missing response errors.
pub(crate) async fn handle(
    connection: &mut Connection,
    resource: &str,
    name: &str,
    console: &Console,
) -> Result<()> {
    let kind = resolve(connection, resource).await?;
    let client = connection.connect().await?;
    let response = reconcile::delete(
        client,
        &kind.api_version,
        &kind.plural,
        name,
        REQUEST_TIMEOUT,
    )
    .await?;
    let key = response_key(&response)?;
    console.success(&format!("deleted {}/{}", key.kind, key.name))?;

    Ok(())
}

fn response_key(response: &Value) -> Result<Key<'_>> {
    let _api_version = field(response, "api_version")?;

    Ok(Key {
        kind: field(response, "kind")?,
        name: field(response, "name")?,
    })
}

fn field<'a>(response: &'a Value, name: &str) -> Result<&'a str> {
    response
        .get(name)
        .and_then(Value::as_str)
        .with_context(|| format!("delete response missing {name}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::response_key;

    #[test]
    fn response_key_requires_key_fields() {
        // ARRANGE
        let valid = json!({
            "api_version": "network.muak.dev/v1alpha1",
            "kind": "Link",
            "name": "link0",
        });
        let missing = json!({"kind": "Link", "name": "link0"});

        // ACT
        let key = response_key(&valid).unwrap();
        let error = response_key(&missing).unwrap_err();

        // ASSERT
        assert_eq!(key.kind, "Link");
        assert_eq!(key.name, "link0");
        assert!(error.to_string().contains("missing api_version"));
    }
}
