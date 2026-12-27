use anyhow::Result;
use api::route::Method;
use api::vm::StopRequest;
use api_http::client::Client;
use tui::console::Console;

use super::REQUEST_TIMEOUT;

/// Starts a VM.
///
/// # Errors
///
/// Returns an error when the API request fails.
pub async fn handle_start(client: &mut Client, vm_id: String, console: &Console) -> Result<()> {
    let path = format!("/v1/vms/{vm_id}/start");
    let request = api_http::client::empty_request(Method::Post, &path)?;
    client.call_empty(request, REQUEST_TIMEOUT).await?;
    console.success(&format!("Started VM: {vm_id}"))?;

    Ok(())
}

/// Stops a VM.
///
/// # Errors
///
/// Returns an error when the API request fails.
pub async fn handle_stop(
    client: &mut Client,
    vm_id: String,
    force: bool,
    console: &Console,
) -> Result<()> {
    let path = format!("/v1/vms/{vm_id}/stop");
    let request = api_http::client::json_request(Method::Post, &path, &StopRequest { force })?;
    client.call_empty(request, REQUEST_TIMEOUT).await?;
    console.success(&format!("Stopped VM: {vm_id}"))?;

    Ok(())
}

/// Deletes a VM.
///
/// # Errors
///
/// Returns an error when the API request fails.
pub async fn handle_delete(client: &mut Client, vm_id: String, console: &Console) -> Result<()> {
    let path = format!("/v1/vms/{vm_id}");
    let request = api_http::client::empty_request(Method::Delete, &path)?;
    client.call_empty(request, REQUEST_TIMEOUT).await?;
    console.success(&format!("Deleted VM: {vm_id}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::REQUEST_TIMEOUT;

    #[test]
    fn lifecycle_uses_default_timeout() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }
}
