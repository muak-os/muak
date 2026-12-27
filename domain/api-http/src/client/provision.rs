//! Typed client calls for provisioning, update, config, and power endpoints.

use core::time::Duration;

use api::endpoint::Endpoint;
use api::error::ApiError;
use api::provision::config::{Document, History, Rollback};
use api::provision::install::{Plan, PlanRequest, Request as InstallRequest};
use api::provision::update::{PrepareRequest, State as UpdateState};
use hyper::Response;
use hyper::body::Incoming;

use super::Client;
use super::request::{self, QueryString};
use crate::body::Body;

/// Builds the raw update apply request for callers that classify responses.
///
/// # Errors
///
/// Returns an invalid request error when the request cannot be built.
pub fn apply_update_request(update_id: &str) -> Result<hyper::Request<Body>, ApiError> {
    request::empty(Endpoint::UpdateApply, &[update_id])
}

/// Fetches the installed configuration document.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn config(client: &mut Client, timeout: Duration) -> Result<Document, ApiError> {
    let request = request::empty(Endpoint::Config, &[])?;

    client.call(request, timeout).await
}

/// Fetches configuration change history.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn config_history(
    client: &mut Client,
    limit: u32,
    timeout: Duration,
) -> Result<History, ApiError> {
    let mut query = QueryString::new();
    query.push_display(Endpoint::ConfigHistory, "limit", &limit)?;
    let request = request::empty_with_query(Endpoint::ConfigHistory, &[], &query)?;

    client.call(request, timeout).await
}

/// Fetches a configuration snapshot by update identifier.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn config_snapshot(
    client: &mut Client,
    update_id: &str,
    timeout: Duration,
) -> Result<Document, ApiError> {
    let request = request::empty(Endpoint::ConfigSnapshot, &[update_id])?;

    client.call(request, timeout).await
}

/// Fetches the default configuration template.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn default_config(client: &mut Client, timeout: Duration) -> Result<Document, ApiError> {
    let request = request::empty(Endpoint::ConfigDefault, &[])?;

    client.call(request, timeout).await
}

/// Starts the NDJSON install stream.
///
/// # Errors
///
/// Returns transport or decoded HTTP errors.
pub async fn install(
    client: &mut Client,
    body: &InstallRequest,
) -> Result<Response<Incoming>, ApiError> {
    let request = request::json(Endpoint::Install, &[], body)?;

    client.send(request).await
}

/// Requests an install plan preflight.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn plan_install(
    client: &mut Client,
    body: &PlanRequest,
    timeout: Duration,
) -> Result<Plan, ApiError> {
    let request = request::json(Endpoint::InstallPlan, &[], body)?;

    client.call(request, timeout).await
}

/// Starts the NDJSON update preparation stream.
///
/// # Errors
///
/// Returns transport or decoded HTTP errors.
pub async fn prepare_update(
    client: &mut Client,
    body: &PrepareRequest,
) -> Result<Response<Incoming>, ApiError> {
    let request = request::json(Endpoint::UpdatePrepare, &[], body)?;

    client.send(request).await
}

/// Triggers a system reboot.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn reboot(client: &mut Client, timeout: Duration) -> Result<(), ApiError> {
    let request = request::empty(Endpoint::PowerReboot, &[])?;

    client.call_empty(request, timeout).await
}

/// Triggers a factory reset.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn reset(client: &mut Client, timeout: Duration) -> Result<(), ApiError> {
    let request = request::empty(Endpoint::Reset, &[])?;

    client.call_empty(request, timeout).await
}

/// Fetches rollback history.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn rollback_history(
    client: &mut Client,
    limit: u32,
    timeout: Duration,
) -> Result<Rollback, ApiError> {
    let mut query = QueryString::new();
    query.push_display(Endpoint::RollbackHistory, "limit", &limit)?;
    let request = request::empty_with_query(Endpoint::RollbackHistory, &[], &query)?;

    client.call(request, timeout).await
}

/// Triggers a system shutdown.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn shutdown(client: &mut Client, timeout: Duration) -> Result<(), ApiError> {
    let request = request::empty(Endpoint::PowerShutdown, &[])?;

    client.call_empty(request, timeout).await
}

/// Fetches the status of an update identifier.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn update_status(
    client: &mut Client,
    update_id: &str,
    timeout: Duration,
) -> Result<UpdateState, ApiError> {
    let request = request::empty(Endpoint::UpdateStatus, &[update_id])?;

    client.call(request, timeout).await
}
