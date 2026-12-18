//! Application wiring shared by the network controller and executor binaries.

pub mod controller;
mod convert;
pub mod executor;
mod settings;

use core::time::Duration;
use std::path::{Path, PathBuf};

use reconcile_runtime::discovery::ResolvedKind;
use reconcile_runtime::failure::RuntimeError;
use reconcile_runtime::transport::ApiClient;

use crate::app::settings::{LINK_API_VERSION, LINK_KIND};

const INITIAL_RETRY_MS: u64 = 100;
const MAX_RETRY_MS: u64 = 5000;

/// Returns the configured reconcile API socket path.
#[must_use = "the socket path must be used to connect"]
pub fn socket_path() -> PathBuf {
    settings::socket_path()
}

/// Resolves the Link kind from the catalog, retrying until the reconcile socket is available.
///
/// # Errors
///
/// Returns [`RuntimeError`] on non-Io failures: when the catalog is malformed or Link is not
/// registered. [`RuntimeError::Io`] failures (socket unavailable or transport errors) are retried
/// with backoff until the API resolves successfully.
pub async fn resolve_link(socket: &Path) -> Result<ResolvedKind, RuntimeError> {
    let mut delay_ms = INITIAL_RETRY_MS;

    loop {
        match resolve_once(socket).await {
            Ok(kind) => return Ok(kind),
            Err(RuntimeError::Io(_)) => {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                delay_ms = delay_ms.saturating_mul(2).min(MAX_RETRY_MS);
            }
            Err(error) => return Err(error),
        }
    }
}

async fn resolve_once(socket: &Path) -> Result<ResolvedKind, RuntimeError> {
    let mut client = ApiClient::connect(socket).await?;

    client.resolve_kind(LINK_API_VERSION, LINK_KIND).await
}
