//! Mixed HTTP/2 JSON and legacy gRPC request handling.

extern crate alloc;

use alloc::sync::Arc;

use api::error::ApiError;
use api::route::{Lookup, Method, Route, Service};
use api_http::Body;
use hyper::body::Incoming;
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::{Request, Response};
use tokio::fs;

use crate::proxy::{self, BackendPool};
use crate::{constants, rbac};

/// Handles an incoming API request over HTTP/2.
///
/// Migrated routes are served as HTTP/2 JSON, while legacy gRPC paths remain
/// proxied for unmigrated services.
///
/// # Errors
///
/// Returns an API error for unmigrated or unknown HTTP routes, failed
/// authorization, or an unavailable backend.
pub async fn handle_request(
    pool: &BackendPool,
    req: Request<Incoming>,
    client_fingerprint: Option<Arc<str>>,
    maintenance_mode: bool,
) -> Result<Response<Body>, ApiError> {
    handle_request_with_auth(pool, req, client_fingerprint, maintenance_mode, None).await
}

/// Handles a request using an explicitly injected auth state when provided.
pub(crate) async fn handle_request_with_auth(
    pool: &BackendPool,
    req: Request<Incoming>,
    client_fingerprint: Option<Arc<str>>,
    maintenance_mode: bool,
    auth: Option<&config::auth::State>,
) -> Result<Response<Body>, ApiError> {
    if grpc_request(&req) {
        handle_grpc(pool, req, client_fingerprint.as_deref(), auth).await
    } else {
        handle_http(
            pool,
            req,
            client_fingerprint.as_deref(),
            maintenance_mode,
            auth,
        )
        .await
    }
}

/// Routes a legacy gRPC request path to the appropriate backend socket.
pub async fn route_request(path: &str) -> Option<&'static str> {
    let vm_socket_exists = if path.starts_with(constants::VM_SERVICE_PREFIX) {
        let exists = fs::try_exists(constants::WORKLOADD_SOCKET)
            .await
            .unwrap_or(false);
        if !exists {
            kmsg::warn!("VM service not available in maintenance mode");
        }

        exists
    } else {
        false
    };

    route_request_with(path, vm_socket_exists)
}

/// Creates a legacy gRPC error response with the given status code and message.
#[must_use = "the error response must be sent to the caller"]
pub fn grpc_error(status: u8, message: &str) -> Response<Body> {
    let mut response = Response::new(Body::Empty);
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/grpc"));
    let status_value = HeaderValue::from_str(&status.to_string())
        .unwrap_or_else(|_error| HeaderValue::from_static("13"));
    headers.insert("grpc-status", status_value);
    let message_value = HeaderValue::from_str(message)
        .unwrap_or_else(|_error| HeaderValue::from_static("internal error"));
    headers.insert("grpc-message", message_value);

    response
}

async fn handle_http(
    pool: &BackendPool,
    req: Request<Incoming>,
    client_fingerprint: Option<&str>,
    maintenance_mode: bool,
    auth: Option<&config::auth::State>,
) -> Result<Response<Body>, ApiError> {
    let path = req.uri().path();
    let method = parse_method(req.method().as_str(), path)?;
    let route = match api::route::resolve(method, path) {
        Lookup::Found { route, .. } => route,
        Lookup::MethodNotAllowed => {
            return Err(ApiError::method_not_allowed("method not allowed"));
        }
        Lookup::NotFound => return Err(ApiError::not_found("route not found")),
    };
    if matches!(route.service, Service::Vm) {
        return Err(ApiError::not_found("route not found"));
    }
    authorize(route, client_fingerprint, maintenance_mode, auth)?;

    let socket_path = pool.socket_for(route.service);
    let (parts, body) = req.into_parts();
    let outgoing = Request::from_parts(parts, Body::Incoming(body));

    match proxy::forward(pool, outgoing, socket_path).await {
        Ok(response) => Ok(response),
        Err(error) => {
            kmsg::error!("Proxy error to {socket_path}: {}", error.message());

            Err(error)
        }
    }
}

async fn handle_grpc(
    pool: &BackendPool,
    req: Request<Incoming>,
    client_fingerprint: Option<&str>,
    auth: Option<&config::auth::State>,
) -> Result<Response<Body>, ApiError> {
    let path = req.uri().path();
    if let Err(error) = rbac::check_access_with_state(path, client_fingerprint, auth) {
        kmsg::warn!("Access denied for {}: {error}", path);

        return Ok(grpc_error(error.grpc_status_code(), &error.grpc_message()));
    }

    let Some(socket_path) = route_request_for_pool(pool, path).await else {
        kmsg::warn!("Unknown service path: {path}");

        return Ok(grpc_error(12, "Unknown service"));
    };

    let outgoing = req.map(Body::Incoming);

    match proxy::forward(pool, outgoing, socket_path).await {
        Ok(response) => Ok(response),
        Err(error) => {
            kmsg::error!("Proxy error to {socket_path}: {}", error.message());

            Ok(grpc_error(
                14,
                &format!("Backend unavailable: {}", error.message()),
            ))
        }
    }
}

fn parse_method(method: &str, path: &str) -> Result<Method, ApiError> {
    Method::parse(method).ok_or_else(|| {
        let known = [Method::Get, Method::Post, Method::Put, Method::Delete]
            .into_iter()
            .any(|candidate| matches!(api::route::resolve(candidate, path), Lookup::Found { .. }));

        if known {
            ApiError::method_not_allowed("method not allowed")
        } else {
            ApiError::not_found("route not found")
        }
    })
}

fn authorize(
    route: &Route,
    client_fingerprint: Option<&str>,
    maintenance_mode: bool,
    auth: Option<&config::auth::State>,
) -> Result<(), ApiError> {
    let requirement = rbac::requirement(route.access)?;

    rbac::enforce_with_state(requirement, client_fingerprint, maintenance_mode, auth).map_err(
        |error| {
            kmsg::warn!("Access denied for {}: {error}", route.pattern);

            error.into_api_error()
        },
    )
}

fn grpc_request(req: &Request<Incoming>) -> bool {
    let grpc_content_type = req
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .eq_ignore_ascii_case("application/grpc")
        });

    req.uri().path().starts_with("/muak.") || grpc_content_type
}

async fn route_request_for_pool<'a>(pool: &'a BackendPool, path: &str) -> Option<&'a str> {
    if !path.starts_with(constants::VM_SERVICE_PREFIX) {
        return None;
    }

    let socket_path = pool.socket_for(Service::Vm);
    let exists = fs::try_exists(socket_path).await.unwrap_or(false);
    if !exists {
        kmsg::warn!("VM service not available in maintenance mode");
    }

    exists.then_some(socket_path)
}

fn route_request_with(path: &str, vm_socket_exists: bool) -> Option<&'static str> {
    if path.starts_with(constants::VM_SERVICE_PREFIX) && vm_socket_exists {
        return Some(constants::WORKLOADD_SOCKET);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header_value<'a>(response: &'a Response<Body>, name: &str) -> Option<&'a str> {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
    }

    #[tokio::test]
    async fn route_request_removed_granola_and_provision_services() {
        // ARRANGE / ACT / ASSERT
        assert_removed_path("/muak.process.v1.ProcessService/List").await;
        assert_removed_path("/muak.service.v1.ServiceStateService/ListServiceStates").await;
        assert_removed_path("/muak.log.v1.LogService/GetLogs").await;
        assert_removed_path("/muak.provision.v1.ProvisionService/Install").await;
        assert_removed_path("/muak.auth.v1.AuthService/SubmitCsr").await;
        assert_removed_path("/muak.security.v1.SecurityService/GetSecurityState").await;
        assert_removed_path("/muak.version.v1.VersionService/GetVersion").await;
    }

    async fn assert_removed_path(path: &str) {
        assert_eq!(route_request(path).await, None, "path {path}");
        assert_eq!(route_request_with(path, true), None, "path {path}");
    }

    #[test]
    fn route_request_maps_vm_only_when_socket_exists() {
        // ARRANGE
        let path = "/muak.vm.v1.VmService/CreateVm";

        // ACT
        let present = route_request_with(path, true);
        let absent = route_request_with(path, false);

        // ASSERT
        assert_eq!(present, Some(constants::WORKLOADD_SOCKET));
        assert_eq!(absent, None);
    }

    #[test]
    fn parse_method_returns_not_found_and_method_not_allowed() {
        // ARRANGE
        let known_path = "/v1/logs";
        let unknown_path = "/v1/does-not-exist";

        // ACT
        let supported = parse_method("GET", known_path);
        let unsupported_known = parse_method("PATCH", known_path);
        let unsupported_unknown = parse_method("PATCH", unknown_path);

        // ASSERT
        assert_eq!(supported, Ok(Method::Get));
        assert_eq!(
            unsupported_known.err().map(|error| error.code()),
            Some(api::error::Code::MethodNotAllowed)
        );
        assert_eq!(
            unsupported_unknown.err().map(|error| error.code()),
            Some(api::error::Code::NotFound)
        );
    }

    #[test]
    fn grpc_error_content_type_and_status_headers() {
        // ARRANGE
        let status_code = 7_u8;
        let message = "permission denied";

        // ACT
        let response = grpc_error(status_code, message);

        // ASSERT
        assert_eq!(response.status().as_u16(), 200);
        assert_eq!(
            header_value(&response, "content-type"),
            Some("application/grpc")
        );
        assert_eq!(header_value(&response, "grpc-status"), Some("7"));
        assert_eq!(
            header_value(&response, "grpc-message"),
            Some("permission denied")
        );
    }

    #[test]
    fn grpc_error_unauthenticated_and_unavailable() {
        // ARRANGE & ACT
        let unauthenticated = grpc_error(16, "client certificate required");
        let unavailable = grpc_error(14, "Backend unavailable: connection refused");

        // ASSERT
        assert_eq!(header_value(&unauthenticated, "grpc-status"), Some("16"));
        assert_eq!(header_value(&unavailable, "grpc-status"), Some("14"));
        assert!(
            header_value(&unavailable, "grpc-message")
                .is_some_and(|text| text.contains("Backend unavailable"))
        );
    }

    #[test]
    fn grpc_error_empty_message() {
        // ARRANGE & ACT
        let response = grpc_error(0, "");

        // ASSERT
        assert_eq!(header_value(&response, "grpc-message"), Some(""));
    }

    #[test]
    fn only_vm_service_prefix_remains() {
        // ARRANGE & ACT & ASSERT
        assert!(constants::VM_SERVICE_PREFIX.ends_with('/'));
        assert!(constants::VM_SERVICE_PREFIX.starts_with('/'));
    }
}
