//! `dmesg` command implementation over the HTTP/2 JSON API.

use anyhow::Result;
use tui::console::Console;

use crate::client::connection::Connection;
use crate::commands::logs;

/// Streams kernel logs.
///
/// # Errors
///
/// Returns an error when the log request fails or output cannot be written.
pub async fn handle(connection: &mut Connection, follow: bool, console: &Console) -> Result<()> {
    logs::handle(
        connection,
        Some("kernel".to_owned()),
        None,
        follow,
        None,
        console,
    )
    .await
}
