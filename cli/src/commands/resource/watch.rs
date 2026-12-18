use anyhow::Result;
use reconcile_api_unix::client::{Client, LineStream};
use tui::console::Console;

use super::catalog::{Catalog, KindInfo};
use super::error;

/// Streams raw NDJSON watch events for one kind until the stream ends.
///
/// # Errors
///
/// Returns catalog resolution, transport, stream or API envelope errors.
pub(crate) async fn handle(client: &mut Client, resource: &str, console: &Console) -> Result<()> {
    let catalog = Catalog::fetch(client).await?;
    let kind = catalog.resolve(resource)?;
    let path = watch_path(kind);
    let mut response = client.stream(&path).await?;
    if !matches!(response.status, 200..300) {
        return Err(stream_error(response.status, &mut response.lines).await);
    }
    while let Some(line) = response.lines.next_line().await? {
        console.write(&format!("{line}\n"))?;
    }

    Ok(())
}

fn watch_path(kind: &KindInfo) -> String {
    format!("/apis/{}/{}?watch=1&from=0", kind.api_version, kind.plural)
}

async fn stream_error(status: u16, lines: &mut LineStream) -> anyhow::Error {
    let mut body = String::new();
    while let Ok(Some(line)) = lines.next_line().await {
        body.push_str(&line);
        body.push('\n');
    }

    anyhow::anyhow!("{}", error::format_error(status, body.as_bytes()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::watch_path;
    use crate::commands::resource::catalog::Catalog;

    #[test]
    fn watch_path_requests_full_history_from_zero() {
        // ARRANGE
        let catalog = Catalog::from_json(&json!({
            "kinds": [{
                "api_version": "network.muak.dev/v1alpha1",
                "kind": "Link",
                "plural": "links",
                "singular": "link",
                "short_names": ["ln"],
                "status": true,
                "conditions": true,
                "print_columns": ["Ready"],
            }],
        }))
        .unwrap();
        let kind = catalog.resolve("links").unwrap();

        // ACT
        let path = watch_path(kind);

        // ASSERT
        assert_eq!(path, "/apis/network.muak.dev/v1alpha1/links?watch=1&from=0");
    }
}
