use anyhow::{Result, anyhow};
use reconcile_client::transport::ApiClient;
use tui::console::Console;

use super::error;

/// Streams raw NDJSON watch events for one kind until the stream ends.
///
/// # Errors
///
/// Returns catalog resolution, transport, stream or API envelope errors.
pub(crate) async fn handle(
    client: &mut ApiClient,
    resource: &str,
    console: &Console,
) -> Result<()> {
    let catalog = client.catalog().await.map_err(error::convert)?;
    let kind = catalog
        .resolve_alias(resource)
        .ok_or_else(|| anyhow!("unknown resource '{resource}'"))?;
    let mut lines = client.watch(kind, 0).await.map_err(error::convert)?;
    while let Some(line) = lines.next_line().await? {
        console.write(&format!("{line}\n"))?;
    }

    Ok(())
}
