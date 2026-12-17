use anyhow::Result;
use reconcile_api_unix::client::{Client, LineStream};
use tui::console::Console;

use super::catalog::Catalog;
use super::error;

/// Streams raw NDJSON watch events for one kind until the stream ends.
///
/// # Errors
///
/// Returns catalog resolution, transport, stream or API envelope errors.
pub(crate) async fn handle(client: &mut Client, resource: &str, console: &Console) -> Result<()> {
    let catalog = Catalog::fetch(client).await?;
    let kind = catalog.resolve(resource)?;
    let path = format!("/apis/{}/{}?watch=1&from=0", kind.api_version, kind.plural);
    let mut response = client.stream(&path).await?;
    if !matches!(response.status, 200..300) {
        return Err(stream_error(response.status, &mut response.lines).await);
    }
    while let Some(line) = response.lines.next_line().await? {
        console.write(&format!("{line}\n"))?;
    }

    Ok(())
}

async fn stream_error(status: u16, lines: &mut LineStream) -> anyhow::Error {
    let mut body = String::new();
    while let Ok(Some(line)) = lines.next_line().await {
        body.push_str(&line);
        body.push('\n');
    }

    anyhow::anyhow!("{}", error::format_error(status, body.as_bytes()))
}
