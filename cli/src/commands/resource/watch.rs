use anyhow::{Error as AnyhowError, Result};
use api::error::ApiError;
use api_http::client::reconcile;
use reconcile_client::path::Target;
use reconcile_client::{WatchLines as _, ops};
use tui::console::Console;

use super::{WATCH_TIMEOUT, resolve};
use crate::client::connection::Connection;

/// Streams raw NDJSON watch events for one kind until the stream ends.
///
/// # Errors
///
/// Returns catalog resolution, transport, stream or formatting errors.
pub(crate) async fn handle(
    connection: &mut Connection,
    resource: &str,
    console: &Console,
) -> Result<()> {
    match tokio::time::timeout(WATCH_TIMEOUT, consume(connection, resource, console)).await {
        Ok(result) => result,
        Err(_elapsed) => Err(AnyhowError::new(ApiError::timeout(
            "resource watch timed out",
        ))),
    }
}

async fn consume(connection: &mut Connection, resource: &str, console: &Console) -> Result<()> {
    let kind = resolve(connection, resource).await?;
    let api = connection.connect().await?;
    let mut adapter = reconcile::Adapter::new(api, WATCH_TIMEOUT);
    let mut lines = ops::watch(
        &mut adapter,
        Target::new(&kind.api_version, &kind.plural, ""),
        0,
    )
    .await
    .map_err(reconcile::flatten_error)?;
    while let Some(line) = lines.next_line().await? {
        console.write(&with_newline(line))?;
    }

    Ok(())
}

fn with_newline(mut line: String) -> String {
    line.push('\n');

    line
}

#[cfg(test)]
mod tests {
    use super::with_newline;

    #[test]
    fn with_newline_preserves_raw_line_text() {
        // ARRANGE
        let line = String::from("{\"type\":\"added\"}");
        let crlf = String::from("{\"type\":\"added\"}\r");

        // ACT
        let plain = with_newline(line);
        let crlf = with_newline(crlf);

        // ASSERT
        assert_eq!(plain, "{\"type\":\"added\"}\n");
        assert_eq!(crlf, "{\"type\":\"added\"}\r\n");
    }
}
