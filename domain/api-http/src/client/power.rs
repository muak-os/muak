//! Typed client calls for power endpoints.

use core::time::Duration;

use api::endpoint::Endpoint;
use api::error::ApiError;

use super::{Client, request};

/// Triggers a system reboot.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn reboot(client: &mut Client, timeout: Duration) -> Result<(), ApiError> {
    let request = request::empty(Endpoint::Reboot, &[])?;

    client.call_empty(request, timeout).await
}

/// Triggers a system shutdown.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn shutdown(client: &mut Client, timeout: Duration) -> Result<(), ApiError> {
    let request = request::empty(Endpoint::Shutdown, &[])?;

    client.call_empty(request, timeout).await
}
