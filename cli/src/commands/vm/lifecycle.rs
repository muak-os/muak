use anyhow::Result;
use api::vm::StopRequest;
use api_http::client::vm;
use tui::console::Console;

use super::REQUEST_TIMEOUT;
use crate::client::connection::Connection;

/// Starts a VM.
///
/// # Errors
///
/// Returns an error when the API request fails.
pub async fn handle_start(
    connection: &mut Connection,
    vm_id: String,
    console: &Console,
) -> Result<()> {
    let client = connection.connect().await?;
    vm::start(client, &vm_id, REQUEST_TIMEOUT).await?;
    console.success(&format!("Started VM: {vm_id}"))?;

    Ok(())
}

/// Stops a VM.
///
/// # Errors
///
/// Returns an error when the API request fails.
pub async fn handle_stop(
    connection: &mut Connection,
    vm_id: String,
    force: bool,
    console: &Console,
) -> Result<()> {
    let request = StopRequest { force };
    let client = connection.connect().await?;
    vm::stop(client, &vm_id, &request, REQUEST_TIMEOUT).await?;
    console.success(&format!("Stopped VM: {vm_id}"))?;

    Ok(())
}

/// Deletes a VM.
///
/// # Errors
///
/// Returns an error when the API request fails.
pub async fn handle_delete(
    connection: &mut Connection,
    vm_id: String,
    console: &Console,
) -> Result<()> {
    let client = connection.connect().await?;
    vm::delete(client, &vm_id, REQUEST_TIMEOUT).await?;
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
