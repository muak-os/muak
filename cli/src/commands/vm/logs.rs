use anyhow::Result;
use api::vm::SerialLog;
use api_http::client::vm;
use tui::console::Console;

use super::REQUEST_TIMEOUT;
use crate::client::connection::Connection;

/// Gets VM serial logs.
///
/// # Errors
///
/// Returns an error when the API request fails or output cannot be written.
pub async fn handle(
    connection: &mut Connection,
    vm_id: String,
    tail: i64,
    console: &Console,
) -> Result<()> {
    let client = connection.connect().await?;
    let SerialLog { output } = vm::serial_log(client, &vm_id, tail, REQUEST_TIMEOUT).await?;
    console.write(&output)?;

    Ok(())
}
