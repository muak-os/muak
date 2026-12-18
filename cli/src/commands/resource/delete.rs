use anyhow::{Result, anyhow};
use reconcile_api_unix::client::Client;
use serde_json::Value;
use tui::console::Console;

use super::catalog::{self, Catalog};
use super::error;

/// Deletes one resource and prints its deleted identity.
///
/// # Errors
///
/// Returns catalog resolution, transport, API or response parsing errors.
pub(crate) async fn handle(
    client: &mut Client,
    resource: &str,
    name: &str,
    console: &Console,
) -> Result<()> {
    let catalog = Catalog::fetch(client).await?;
    let kind = catalog.resolve(resource)?;
    catalog::validate_name(name)?;
    let path = format!("/apis/{}/{}/{}", kind.api_version, kind.plural, name);
    let response = client.request("DELETE", &path, None).await?;
    let value = error::success_json(&response)?;
    let deleted_kind = value
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("invalid delete response: missing kind"))?;
    let deleted_name = value
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("invalid delete response: missing name"))?;
    console.success(&format!("deleted {deleted_kind}/{deleted_name}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::catalog::Catalog;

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
                "print_columns": ["Ready"],
            }],
        }))
        .unwrap()
    }

    #[test]
    fn delete_resolves_kind_and_validates_name() {
        // ARRANGE
        let catalog = catalog();

        // ACT
        let kind = catalog.resolve("ln").unwrap();
        let valid = super::catalog::validate_name("muak-dummy0");
        let invalid = super::catalog::validate_name("a/b");

        // ASSERT
        assert_eq!(kind.api_version, "muak.dev/v1");
        assert_eq!(kind.plural, "links");
        valid.expect("valid name");
        invalid.unwrap_err();
    }
}
