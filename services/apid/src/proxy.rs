//! HTTP/2 reverse proxy to backend UNIX sockets with connection pooling.

use core::time::Duration;
use std::collections::HashMap;
use std::path::Path;

use api::error::ApiError;
use api::route::Service;
use api_http::body::Body;
use api_http::client::Client;
use hyper::header::{CONNECTION, HOST, HeaderMap, HeaderName};
use hyper::{Request, Response, Uri, Version};
use tokio::sync::Mutex;

use crate::constants::{self, GRANOLA_SOCKET, PROVISIOND_SOCKET, WORKLOADD_SOCKET};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const HOP_BY_HOP_HEADERS: [&str; 9] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// Maintains persistent HTTP/2 connections to backend UNIX sockets.
pub struct BackendPool {
    senders: HashMap<String, Mutex<Option<Client>>>,
    socket_overrides: HashMap<&'static str, String>,
}

impl Default for BackendPool {
    fn default() -> Self {
        Self::new()
    }
}

impl BackendPool {
    /// Creates a new pool with an entry for each known backend socket.
    #[must_use = "dropping it discards the proxy routing table"]
    pub fn new() -> Self {
        let mut pool = Self {
            senders: HashMap::new(),
            socket_overrides: HashMap::new(),
        };
        for socket in [WORKLOADD_SOCKET, GRANOLA_SOCKET, PROVISIOND_SOCKET] {
            pool.senders.insert(socket.to_owned(), Mutex::new(None));
        }

        pool
    }

    /// Creates a pool with a single entry for the given socket path.
    #[must_use = "dropping it discards the proxy routing table"]
    pub fn from_socket(path: &str) -> Self {
        let mut senders = HashMap::new();
        senders.insert(path.to_owned(), Mutex::new(None));

        Self {
            senders,
            socket_overrides: HashMap::new(),
        }
    }

    /// Creates a pool whose provisiond routes point at `socket_path`.
    #[must_use = "dropping it discards the proxy routing table"]
    pub fn with_provisiond_socket(socket_path: &str) -> Self {
        let mut pool = Self::new();
        pool.override_socket(PROVISIOND_SOCKET, socket_path);

        pool
    }

    /// Creates a pool whose granola routes point at `socket_path`.
    #[must_use = "dropping it discards the proxy routing table"]
    pub fn with_granola_socket(socket_path: &str) -> Self {
        let mut pool = Self::new();
        pool.override_socket(GRANOLA_SOCKET, socket_path);

        pool
    }

    /// Creates a pool whose workloadd routes point at `socket_path`.
    #[must_use = "dropping it discards the proxy routing table"]
    pub fn with_workloadd_socket(socket_path: &str) -> Self {
        let mut pool = Self::new();
        pool.override_socket(WORKLOADD_SOCKET, socket_path);

        pool
    }

    /// Returns the backend socket path that serves `service`.
    #[must_use = "callers need the backend socket to forward the request"]
    pub fn socket_for(&self, service: Service) -> &str {
        let default = constants::backend_socket(service);

        self.socket_overrides
            .get(default)
            .map_or(default, String::as_str)
    }

    // Redirects a default backend socket to an alternative path for tests.
    fn override_socket(&mut self, default: &'static str, actual: &str) {
        self.socket_overrides.insert(default, actual.to_owned());
        self.senders
            .entry(actual.to_owned())
            .or_insert_with(|| Mutex::new(None));
    }

    // Acquires a ready client handle, reusing a cached connection or opening a
    // fresh one when none is alive.
    async fn acquire(&self, socket_path: &str) -> Result<Client, ApiError> {
        let entry = self.senders.get(socket_path).ok_or_else(|| {
            ApiError::unavailable(format!("Unknown backend socket: {socket_path}"))
        })?;

        let cached = cached_client(entry).await;
        if let Some(client) = cached {
            return Ok(client);
        }

        let client = connect(socket_path).await?;
        let mut guard = entry.lock().await;
        *guard = Some(client.clone());

        Ok(client)
    }

    // Clears the cached connection for a socket so the next request reconnects.
    async fn invalidate(&self, socket_path: &str) {
        if let Some(entry) = self.senders.get(socket_path) {
            let mut guard = entry.lock().await;
            *guard = None;
        }
    }
}

/// Proxies a request to a backend service, reusing pooled connections.
///
/// # Errors
///
/// Returns `Unavailable` when the backend socket is unknown, unreachable, or
/// the request cannot be sent.
pub async fn forward(
    pool: &BackendPool,
    req: Request<Body>,
    socket_path: &str,
) -> Result<Response<Body>, ApiError> {
    let mut client = pool.acquire(socket_path).await?;
    // Hyper's HTTP/2 client requires an absolute URI for HTTP/2-version
    // requests; forwarded requests carry a relative path from the inbound
    // connection, which is accepted for HTTP/1.1-version requests.
    let (mut parts, body) = req.into_parts();
    strip_hop_by_hop(&mut parts.headers);
    parts.uri = relative_uri(parts.uri)?;
    parts.version = Version::HTTP_11;
    let req = Request::from_parts(parts, body);

    match client.send(req).await {
        Ok(response) => Ok(response.map(Body::Incoming)),
        Err(error) => {
            pool.invalidate(socket_path).await;

            Err(ApiError::unavailable(format!(
                "Failed to send request to backend socket at {socket_path}: {}",
                error.message()
            )))
        }
    }
}

/// Strips hop-by-hop headers and the inbound Host header.
///
/// Client `Connection` nominations never remove the gateway-owned client
/// fingerprint header; callers must sanitize before inserting identity.
pub(crate) fn strip_hop_by_hop(headers: &mut HeaderMap) {
    let nominated: Vec<HeaderName> = headers
        .get_all(CONNECTION)
        .iter()
        .flat_map(|value| value.as_bytes().split(|byte| *byte == b','))
        .filter_map(|token| HeaderName::from_bytes(token.trim_ascii()).ok())
        .collect();

    for name in HOP_BY_HOP_HEADERS {
        let _removed = headers.remove(name);
    }
    let _removed = headers.remove(HOST);
    for name in nominated {
        if name.as_str() != api_http::header::CLIENT_FINGERPRINT {
            let _removed = headers.remove(name);
        }
    }
}

// Rebuilds a forwarded URI as origin-form, preserving only path and query.
fn relative_uri(uri: Uri) -> Result<Uri, ApiError> {
    let mut parts = uri.into_parts();
    parts.scheme = None;
    parts.authority = None;
    Uri::from_parts(parts).map_err(|error| {
        ApiError::invalid_request(format!("Failed to build forwarded URI: {error}"))
    })
}

// Returns a ready cached client, clearing a dead cached connection.
async fn cached_client(entry: &Mutex<Option<Client>>) -> Option<Client> {
    let mut guard = entry.lock().await;
    let cached = guard.as_ref().filter(|client| client.is_ready()).cloned();
    if cached.is_none() {
        *guard = None;
    }

    cached
}

// Opens a UNIX stream and completes an HTTP/2 client handshake.
async fn connect(socket_path: &str) -> Result<Client, ApiError> {
    api_http::client::connect_unix(Path::new(socket_path), CONNECT_TIMEOUT)
        .await
        .map_err(|error| connect_error(socket_path, &error))
}

// Maps any connect or handshake failure, including timeouts, to Unavailable.
fn connect_error(socket_path: &str, error: &ApiError) -> ApiError {
    ApiError::unavailable(format!(
        "Failed to connect to backend socket at {socket_path}: {}",
        error.message()
    ))
}

#[cfg(test)]
mod tests {
    use api::error::Code;

    use super::*;

    #[test]
    fn pool_has_all_backends() {
        // ACT
        let pool = BackendPool::new();

        // ASSERT
        assert!(pool.senders.contains_key(WORKLOADD_SOCKET));
        assert!(pool.senders.contains_key(GRANOLA_SOCKET));
        assert!(pool.senders.contains_key(PROVISIOND_SOCKET));
    }

    #[test]
    fn pool_from_socket() {
        // ACT
        let pool = BackendPool::from_socket("/tmp/test.sock");

        // ASSERT
        assert!(pool.senders.contains_key("/tmp/test.sock"));
        assert_eq!(pool.senders.len(), 1);
    }

    #[test]
    fn pool_maps_services_to_default_and_overridden_sockets() {
        // ARRANGE
        let overridden = "/tmp/overridden-granola.sock";
        let pool = BackendPool::with_granola_socket(overridden);

        // ACT & ASSERT
        assert_eq!(pool.socket_for(Service::Auth), PROVISIOND_SOCKET);
        assert_eq!(pool.socket_for(Service::Provision), PROVISIOND_SOCKET);
        assert_eq!(pool.socket_for(Service::Security), PROVISIOND_SOCKET);
        assert_eq!(pool.socket_for(Service::Version), PROVISIOND_SOCKET);
        assert_eq!(pool.socket_for(Service::Log), overridden);
        assert_eq!(pool.socket_for(Service::ServiceState), overridden);
        assert_eq!(pool.socket_for(Service::Vm), WORKLOADD_SOCKET);
    }

    #[test]
    fn pool_overrides_provisiond_socket() {
        // ARRANGE
        let overridden = "/tmp/overridden-provisiond.sock";
        let pool = BackendPool::with_provisiond_socket(overridden);

        // ACT & ASSERT
        assert_eq!(pool.socket_for(Service::Auth), overridden);
        assert_eq!(pool.socket_for(Service::Provision), overridden);
        assert_eq!(pool.socket_for(Service::Security), overridden);
        assert_eq!(pool.socket_for(Service::Version), overridden);
        assert_eq!(pool.socket_for(Service::Log), GRANOLA_SOCKET);
    }

    #[test]
    fn pool_overrides_workloadd_socket() {
        // ARRANGE
        let overridden = "/tmp/overridden-workloadd.sock";
        let pool = BackendPool::with_workloadd_socket(overridden);

        // ACT & ASSERT
        assert_eq!(pool.socket_for(Service::Vm), overridden);
        assert_eq!(pool.socket_for(Service::Log), GRANOLA_SOCKET);
        assert_eq!(pool.socket_for(Service::Auth), PROVISIOND_SOCKET);
    }

    #[tokio::test]
    async fn acquire_unknown_socket_errors() {
        // ARRANGE
        let pool = BackendPool::new();

        // ACT
        let result = pool.acquire("/nonexistent.sock").await;

        // ASSERT
        assert_eq!(
            result.err().map(|error| error.code()),
            Some(Code::Unavailable)
        );
    }

    #[test]
    fn connect_handshake_timeout_maps_to_unavailable() {
        // ARRANGE
        let timeout = ApiError::timeout("connection timed out");

        // ACT
        let mapped = connect_error("/tmp/backend.sock", &timeout);

        // ASSERT
        assert_eq!(mapped.code(), Code::Unavailable);
        assert!(mapped.message().contains("Failed to connect"));
        assert!(mapped.message().contains("connection timed out"));
    }
}
