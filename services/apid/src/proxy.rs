//! HTTP/2 reverse proxy to backend UNIX sockets with connection pooling.

use core::time::Duration;
use std::path::Path;

use api::error::ApiError;
use api_http::body::Body;
use api_http::client::Client;
use hyper::header::{CONNECTION, HOST, HeaderMap, HeaderName};
use hyper::{Request, Response, Uri, Version};
use tokio::sync::Mutex;

use crate::constants::{Backend, SocketPaths};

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

/// Maintains persistent HTTP/2 connections in fixed backend slots.
pub struct BackendPool {
    clients: [Mutex<Option<Client>>; Backend::COUNT],
    sockets: SocketPaths,
}

impl Default for BackendPool {
    fn default() -> Self {
        Self::new()
    }
}

impl BackendPool {
    /// Creates a pool with production socket paths.
    #[must_use = "dropping it discards the proxy routing table"]
    pub fn new() -> Self {
        Self::with_sockets(SocketPaths::default())
    }

    /// Creates a pool with the given backend socket configuration.
    #[must_use = "dropping it discards the proxy routing table"]
    pub fn with_sockets(sockets: SocketPaths) -> Self {
        Self {
            clients: core::array::from_fn(|_| Mutex::new(None)),
            sockets,
        }
    }

    /// Returns the configured socket path for a backend slot.
    #[must_use = "callers need the socket path to reach the backend"]
    pub fn socket(&self, backend: Backend) -> &str {
        self.sockets.socket(backend)
    }

    // Acquires a ready client handle, reusing a cached connection or opening a
    // fresh one when none is alive.
    async fn acquire(&self, backend: Backend) -> Result<Client, ApiError> {
        let slot = self
            .clients
            .get(backend.index())
            .ok_or_else(|| ApiError::unavailable(format!("Unknown backend slot: {backend:?}")))?;
        if let Some(client) = cached_client(slot).await {
            return Ok(client);
        }

        let client = connect(self.socket(backend)).await?;
        let mut guard = slot.lock().await;
        *guard = Some(client.clone());

        Ok(client)
    }

    // Clears the cached connection for a backend so the next request reconnects.
    async fn invalidate(&self, backend: Backend) {
        if let Some(slot) = self.clients.get(backend.index()) {
            let mut guard = slot.lock().await;
            *guard = None;
        }
    }
}

/// Proxies a request to a backend slot, reusing pooled connections.
///
/// # Errors
///
/// Returns `Unavailable` when the backend socket is unreachable or the request
/// cannot be sent.
pub async fn forward(
    pool: &BackendPool,
    req: Request<Body>,
    backend: Backend,
) -> Result<Response<Body>, ApiError> {
    let socket_path = pool.socket(backend);
    let mut client = pool.acquire(backend).await?;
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
            pool.invalidate(backend).await;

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
        if name.as_str() != api_http::CLIENT_FINGERPRINT {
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
    use api::route::Service;

    use super::*;
    use crate::constants::{
        AUTHD_SOCKET, GRANOLA_SOCKET, POWERD_SOCKET, PROVISIOND_SOCKET, WORKLOADD_SOCKET,
    };

    #[test]
    fn pool_has_a_slot_for_every_backend() {
        // ARRANGE
        let pool = BackendPool::new();

        // ACT & ASSERT
        for backend in Backend::ALL {
            assert_eq!(pool.socket(backend), backend.default_socket());
        }
        assert_eq!(pool.clients.len(), Backend::COUNT);
    }

    #[test]
    fn pool_maps_services_to_default_and_overridden_sockets() {
        // ARRANGE
        let overridden = "/tmp/overridden-granola.sock";
        let pool = BackendPool::with_sockets(
            SocketPaths::default().with_socket(Backend::Granola, overridden),
        );

        // ACT & ASSERT
        assert_eq!(
            pool.socket(Backend::for_service(Service::Auth)),
            AUTHD_SOCKET
        );
        assert_eq!(
            pool.socket(Backend::for_service(Service::Power)),
            POWERD_SOCKET
        );
        assert_eq!(
            pool.socket(Backend::for_service(Service::Provision)),
            PROVISIOND_SOCKET
        );
        assert_eq!(
            pool.socket(Backend::for_service(Service::Security)),
            PROVISIOND_SOCKET
        );
        assert_eq!(
            pool.socket(Backend::for_service(Service::Version)),
            PROVISIOND_SOCKET
        );
        assert_eq!(pool.socket(Backend::for_service(Service::Log)), overridden);
        assert_eq!(
            pool.socket(Backend::for_service(Service::ServiceState)),
            overridden
        );
        assert_eq!(
            pool.socket(Backend::for_service(Service::Vm)),
            WORKLOADD_SOCKET
        );
    }

    #[test]
    fn pool_overrides_provisiond_socket() {
        // ARRANGE
        let overridden = "/tmp/overridden-provisiond.sock";
        let pool = BackendPool::with_sockets(
            SocketPaths::default().with_socket(Backend::Provisiond, overridden),
        );

        // ACT & ASSERT
        assert_eq!(pool.socket(Backend::Provisiond), overridden);
        assert_eq!(pool.socket(Backend::Granola), GRANOLA_SOCKET);
        assert_eq!(pool.socket(Backend::Workloadd), WORKLOADD_SOCKET);
        assert_eq!(pool.socket(Backend::Authd), AUTHD_SOCKET);
        assert_eq!(pool.socket(Backend::Powerd), POWERD_SOCKET);
    }

    #[test]
    fn pool_overrides_workloadd_socket() {
        // ARRANGE
        let overridden = "/tmp/overridden-workloadd.sock";
        let pool = BackendPool::with_sockets(
            SocketPaths::default().with_socket(Backend::Workloadd, overridden),
        );

        // ACT & ASSERT
        assert_eq!(pool.socket(Backend::Workloadd), overridden);
        assert_eq!(pool.socket(Backend::Granola), GRANOLA_SOCKET);
        assert_eq!(pool.socket(Backend::Provisiond), PROVISIOND_SOCKET);
        assert_eq!(pool.socket(Backend::Authd), AUTHD_SOCKET);
        assert_eq!(pool.socket(Backend::Powerd), POWERD_SOCKET);
    }

    #[test]
    fn pool_overrides_authd_socket() {
        // ARRANGE
        let overridden = "/tmp/overridden-authd.sock";
        let pool = BackendPool::with_sockets(
            SocketPaths::default().with_socket(Backend::Authd, overridden),
        );

        // ACT & ASSERT
        assert_eq!(pool.socket(Backend::Authd), overridden);
        assert_eq!(pool.socket(Backend::Granola), GRANOLA_SOCKET);
        assert_eq!(pool.socket(Backend::Provisiond), PROVISIOND_SOCKET);
        assert_eq!(pool.socket(Backend::Workloadd), WORKLOADD_SOCKET);
        assert_eq!(pool.socket(Backend::Powerd), POWERD_SOCKET);
    }

    #[test]
    fn pool_overrides_powerd_socket() {
        // ARRANGE
        let overridden = "/tmp/overridden-powerd.sock";
        let pool = BackendPool::with_sockets(
            SocketPaths::default().with_socket(Backend::Powerd, overridden),
        );

        // ACT & ASSERT
        assert_eq!(pool.socket(Backend::Powerd), overridden);
        assert_eq!(pool.socket(Backend::Granola), GRANOLA_SOCKET);
        assert_eq!(pool.socket(Backend::Provisiond), PROVISIOND_SOCKET);
        assert_eq!(pool.socket(Backend::Workloadd), WORKLOADD_SOCKET);
        assert_eq!(pool.socket(Backend::Authd), AUTHD_SOCKET);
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
