use anyhow::{Result, anyhow};
use reconcile_client::transport::ApiClient;
use tui::console::Console;

use super::error;

/// Deletes one resource and prints its deleted identity.
///
/// # Errors
///
/// Returns catalog resolution, transport, API or response parsing errors.
pub(crate) async fn handle(
    client: &mut ApiClient,
    resource: &str,
    name: &str,
    console: &Console,
) -> Result<()> {
    let catalog = client.catalog().await.map_err(error::convert)?;
    let kind = catalog
        .resolve_alias(resource)
        .ok_or_else(|| anyhow!("unknown resource '{resource}'"))?;
    let deleted = client
        .delete_resource_unpinned(kind, name)
        .await
        .map_err(error::convert)?;
    console.success(&format!("deleted {}/{}", deleted.kind, deleted.name))?;

    Ok(())
}
