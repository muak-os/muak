//! HTTP/2 JSON request handling and authorization.

extern crate alloc;

use alloc::sync::Arc;

use api::error::ApiError;
use api::route::{Lookup, Method, Route};
use api_http::body::Body;
use config::auth::State;
use hyper::body::Incoming;
use hyper::{Request, Response};

use crate::proxy::{self, BackendPool};
use crate::rbac;

/// Handles an incoming API request over HTTP/2.
///
/// # Errors
///
/// Returns an API error for unknown HTTP routes, failed authorization, or an
/// unavailable backend.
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
    auth: Option<&State>,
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
    authorize(route, client_fingerprint.as_deref(), maintenance_mode, auth)?;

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
    auth: Option<&State>,
) -> Result<(), ApiError> {
    let requirement = rbac::requirement(route.access)?;

    rbac::enforce_with_state(requirement, client_fingerprint, maintenance_mode, auth).map_err(
        |error| {
            kmsg::warn!("Access denied for {}: {error}", route.pattern);

            error.into_api_error()
        },
    )
}

#[cfg(test)]
mod tests {
    use api::error::Code;

    use super::*;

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
            Some(Code::MethodNotAllowed)
        );
        assert_eq!(
            unsupported_unknown.err().map(|error| error.code()),
            Some(Code::NotFound)
        );
    }
}
