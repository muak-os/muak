//! `dmesg` command implementation over the HTTP/2 JSON API.

use anyhow::Result;
use api_http::client::Client;
use tui::console::Console;

use crate::commands::logs;

/// Streams kernel logs.
///
/// # Errors
///
/// Returns an error when the log request fails or output cannot be written.
pub async fn handle(client: &mut Client, follow: bool, console: &Console) -> Result<()> {
    logs::handle(
        client,
        Some("kernel".to_owned()),
        None,
        follow,
        None,
        console,
    )
    .await
}
