//! Typed client calls for virtual machine endpoints.

use core::time::Duration;

use api::endpoint::Endpoint;
use api::error::ApiError;
use api::vm::{CreateRequest, CreateResponse, Info, List, SerialLog, StopRequest, UploadResponse};

use super::Client;
use super::request::{self, QueryString};
use crate::body::Body;

/// Creates a virtual machine.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn create(
    client: &mut Client,
    body: &CreateRequest,
    timeout: Duration,
) -> Result<CreateResponse, ApiError> {
    let request = request::json(Endpoint::VmCreate, &[], body)?;

    client.call(request, timeout).await
}

/// Deletes a virtual machine.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn delete(client: &mut Client, vm_id: &str, timeout: Duration) -> Result<(), ApiError> {
    let request = request::empty(Endpoint::VmDelete, &[vm_id])?;

    client.call_empty(request, timeout).await
}

/// Fetches one virtual machine.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn get(client: &mut Client, vm_id: &str, timeout: Duration) -> Result<Info, ApiError> {
    let request = request::empty(Endpoint::VmGet, &[vm_id])?;

    client.call(request, timeout).await
}

/// Lists virtual machines.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn list(client: &mut Client, timeout: Duration) -> Result<List, ApiError> {
    let request = request::empty(Endpoint::VmList, &[])?;

    client.call(request, timeout).await
}

/// Fetches serial log output for a virtual machine.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn serial_log(
    client: &mut Client,
    vm_id: &str,
    tail_lines: i64,
    timeout: Duration,
) -> Result<SerialLog, ApiError> {
    let mut query = QueryString::new();
    query.push_display(Endpoint::VmSerialLog, "tail_lines", &tail_lines)?;
    let request = request::empty_with_query(Endpoint::VmSerialLog, &[vm_id], &query)?;

    client.call(request, timeout).await
}

/// Starts a virtual machine.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn start(client: &mut Client, vm_id: &str, timeout: Duration) -> Result<(), ApiError> {
    let request = request::empty(Endpoint::VmStart, &[vm_id])?;

    client.call_empty(request, timeout).await
}

/// Stops a virtual machine.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn stop(
    client: &mut Client,
    vm_id: &str,
    body: &StopRequest,
    timeout: Duration,
) -> Result<(), ApiError> {
    let request = request::json(Endpoint::VmStop, &[vm_id], body)?;

    client.call_empty(request, timeout).await
}

/// Uploads a raw file body to a virtual machine.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn upload_file(
    client: &mut Client,
    vm_id: &str,
    filename: &str,
    body: Body,
    timeout: Duration,
) -> Result<UploadResponse, ApiError> {
    let mut query = QueryString::new();
    query.push(Endpoint::VmUpload, "filename", filename)?;
    let request = request::raw(
        Endpoint::VmUpload,
        &[vm_id],
        &query,
        "application/octet-stream",
        body,
    )?;

    client.call(request, timeout).await
}
