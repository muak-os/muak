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
