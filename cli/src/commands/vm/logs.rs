use anyhow::Result;
use api::vm::SerialLog;
use api_http::client::{Client, vm};
use tui::console::Console;

use super::REQUEST_TIMEOUT;

/// Gets VM serial logs.
///
/// # Errors
///
/// Returns an error when the API request fails or output cannot be written.
pub async fn handle(
    client: &mut Client,
    vm_id: String,
    tail: i64,
    console: &Console,
) -> Result<()> {
    let SerialLog { output } = vm::serial_log(client, &vm_id, tail, REQUEST_TIMEOUT).await?;
    console.write(&output)?;

    Ok(())
}
