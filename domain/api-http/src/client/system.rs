//! Typed client calls for system-level endpoints.

use core::time::Duration;

use api::endpoint::Endpoint;
use api::error::ApiError;
use api::security::State as SecurityState;
use api::service::List as ServiceList;
use api::version::Info;

use super::{Client, request};

/// Fetches the reported Secure Boot state.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn security(client: &mut Client, timeout: Duration) -> Result<SecurityState, ApiError> {
    let request = request::empty(Endpoint::Security, &[])?;

    client.call(request, timeout).await
}

/// Fetches the latest supervised service snapshot.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn services(client: &mut Client, timeout: Duration) -> Result<ServiceList, ApiError> {
    let request = request::empty(Endpoint::Services, &[])?;

    client.call(request, timeout).await
}

/// Fetches server version information.
///
/// # Errors
///
/// Returns `Timeout`, transport, or decoded HTTP errors.
pub async fn version(client: &mut Client, timeout: Duration) -> Result<Info, ApiError> {
    let request = request::empty(Endpoint::Version, &[])?;

    client.call(request, timeout).await
}
