//! Typed client calls for disk inventory and wipe endpoints.

use core::time::Duration;

use api::endpoint::Endpoint;
use api::error::ApiError;
use api::provision::disks::{List, WipePreview, WipeRequest, WipeResult};

use super::{Client, request};

/// Lists available disks.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn list(client: &mut Client, timeout: Duration) -> Result<List, ApiError> {
    let request = request::empty(Endpoint::Disks, &[])?;

    client.call(request, timeout).await
}

/// Requests a disk wipe preview without modifying the disk.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn preview_wipe(
    client: &mut Client,
    body: &WipeRequest,
    timeout: Duration,
) -> Result<WipePreview, ApiError> {
    let request = request::json(Endpoint::DiskWipePreview, &[], body)?;

    client.call(request, timeout).await
}

/// Executes a disk wipe.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn wipe(
    client: &mut Client,
    body: &WipeRequest,
    timeout: Duration,
) -> Result<WipeResult, ApiError> {
    let request = request::json(Endpoint::DiskWipe, &[], body)?;

    client.call(request, timeout).await
}
