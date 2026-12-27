use anyhow::Result;
use api::route::Method;
use api::vm::SerialLog;
use api_http::client::Client;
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
    let path = format!("/v1/vms/{vm_id}/serial-log?tail_lines={tail}");
    let request = api_http::client::empty_request(Method::Get, &path)?;
    let SerialLog { output } = client.call(request, REQUEST_TIMEOUT).await?;
    console.write(&output)?;

    Ok(())
}
