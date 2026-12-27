//! Typed client calls for log endpoints.

use core::time::Duration;

use api::endpoint::Endpoint;
use api::error::ApiError;
use api::log::Entries;
use hyper::Response;
use hyper::body::Incoming;

use super::Client;
use super::request::{self, QueryString};

/// Starts a live NDJSON log stream with an optional service filter.
///
/// # Errors
///
/// Returns transport or decoded HTTP errors.
pub async fn follow(
    client: &mut Client,
    service: Option<&str>,
) -> Result<Response<Incoming>, ApiError> {
    let mut query = QueryString::new();
    if let Some(service) = service {
        query.push(Endpoint::LogsFollow, "service", service)?;
    }
    let request = request::empty_with_query(Endpoint::LogsFollow, &[], &query)?;

    client.send(request).await
}

/// Fetches stored log entries with optional service and tail filters.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn list(
    client: &mut Client,
    service: Option<&str>,
    tail: u32,
    timeout: Duration,
) -> Result<Entries, ApiError> {
    let mut query = QueryString::new();
    if let Some(service) = service {
        query.push(Endpoint::Logs, "service", service)?;
    }
    if tail != 0 {
        query.push_display(Endpoint::Logs, "tail", &tail)?;
    }
    let request = request::empty_with_query(Endpoint::Logs, &[], &query)?;

    client.call(request, timeout).await
}
