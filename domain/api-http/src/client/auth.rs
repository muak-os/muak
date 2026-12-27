//! Typed client calls for authentication and enrollment endpoints.

use core::time::Duration;

use api::auth::{
    ApproveCsrRequest, ApproveCsrResponse, CsrState, PendingCsrs, SubmitCsrRequest,
    SubmitCsrResponse, Users,
};
use api::endpoint::Endpoint;
use api::error::ApiError;

use super::{Client, request};

/// Submits a certificate signing request.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn submit_csr(
    client: &mut Client,
    body: &SubmitCsrRequest,
    timeout: Duration,
) -> Result<SubmitCsrResponse, ApiError> {
    let request = request::json(Endpoint::AuthCsrSubmit, &[], body)?;

    client.call(request, timeout).await
}

/// Fetches the enrollment status for a CSR fingerprint.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn csr_status(
    client: &mut Client,
    fingerprint: &str,
    timeout: Duration,
) -> Result<CsrState, ApiError> {
    let request = request::empty(Endpoint::AuthCsrStatus, &[fingerprint])?;

    client.call(request, timeout).await
}

/// Lists pending certificate signing requests.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn list_pending_csrs(
    client: &mut Client,
    timeout: Duration,
) -> Result<PendingCsrs, ApiError> {
    let request = request::empty(Endpoint::AuthCsrList, &[])?;

    client.call(request, timeout).await
}

/// Approves a pending certificate signing request.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn approve_csr(
    client: &mut Client,
    fingerprint: &str,
    body: &ApproveCsrRequest,
    timeout: Duration,
) -> Result<ApproveCsrResponse, ApiError> {
    let request = request::json(Endpoint::AuthCsrApprove, &[fingerprint], body)?;

    client.call(request, timeout).await
}

/// Lists authorized clients and revoked fingerprints.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn list_users(client: &mut Client, timeout: Duration) -> Result<Users, ApiError> {
    let request = request::empty(Endpoint::AuthUserList, &[])?;

    client.call(request, timeout).await
}

/// Revokes an authorized client certificate.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn revoke_user(
    client: &mut Client,
    fingerprint: &str,
    timeout: Duration,
) -> Result<(), ApiError> {
    let request = request::empty(Endpoint::AuthUserRevoke, &[fingerprint])?;

    client.call_empty(request, timeout).await
}

/// Acknowledges a completed enrollment for a CSR fingerprint.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn ack_enrollment(
    client: &mut Client,
    fingerprint: &str,
    timeout: Duration,
) -> Result<(), ApiError> {
    let request = request::empty(Endpoint::AuthEnrollmentAck, &[fingerprint])?;

    client.call_empty(request, timeout).await
}
