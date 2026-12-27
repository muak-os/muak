//! HTTP/2 JSON service implementations for provisiond.

pub(crate) mod auth;
pub(crate) mod checks;
pub(crate) mod inventory;
pub(crate) mod plan;
pub(crate) mod provision;
pub(crate) mod security;
pub(crate) mod version;

use std::path::Path;

use api::error::ApiError;
use api::route::{Lookup, Method, Params, Route, Service};
use api_http::body::Body;
use api_http::query::Query;
use config::system::CONFIG_PATH;
use hyper::body::Incoming;
use hyper::{Request, Response};

/// Handles an incoming API request using the live installed-state check.
///
/// # Errors
///
/// Returns an API error for unknown routes, invalid parameters, validation
/// failures, or handler failures.
pub(crate) async fn handle_request(req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
    handle_with_installed(req, is_installed()).await
}

/// Handles an incoming API request with an explicit installed-state value.
///
/// # Errors
///
/// Returns an API error for unknown routes, invalid parameters, validation
/// failures, or handler failures.
pub(crate) async fn handle_with_installed(
    req: Request<Incoming>,
    installed: bool,
) -> Result<Response<Body>, ApiError> {
    let path = req.uri().path().to_owned();
    let (route, params) = lookup(req.method().as_str(), &path)?;
    if !is_own_service(route.service) {
        return Err(ApiError::not_found("route not found"));
    }
    let query = query_for(route.pattern, req.uri().query())?;
    let fingerprint = params
        .get("fingerprint")
        .map(api_http::query::parse_path_param)
        .transpose()?;
    let update_id = params
        .get("update_id")
        .map(api_http::query::parse_path_param)
        .transpose()?;

    match (route.method, route.pattern) {
        (Method::Post, "/v1/auth/csrs") => auth::csr::submit(req).await,
        (Method::Get, "/v1/auth/csrs/{fingerprint}") => {
            auth::csr::status(&required(fingerprint, "fingerprint")?)
        }
        (Method::Get, "/v1/auth/csrs") => auth::csr::list().await,
        (Method::Post, "/v1/auth/csrs/{fingerprint}/approve") => {
            auth::csr::approve(&required(fingerprint, "fingerprint")?, req).await
        }
        (Method::Delete, "/v1/auth/users/{fingerprint}") => {
            auth::cert::revoke(&required(fingerprint, "fingerprint")?)
        }
        (Method::Get, "/v1/auth/users") => auth::users::list(installed),
        (Method::Post, "/v1/auth/enrollments/{fingerprint}/ack") => {
            auth::cert::ack(&required(fingerprint, "fingerprint")?).await
        }
        (Method::Get, "/v1/security") => security::get(),
        (Method::Get, "/v1/version") => version::get(),
        (Method::Post, "/v1/install/plan") => provision::install::plan(req).await,
        (Method::Post, "/v1/install") => provision::install::run(req).await,
        (Method::Post, "/v1/updates/prepare") => provision::updates::prepare(req, installed).await,
        (Method::Post, "/v1/updates/{update_id}/apply") => {
            provision::updates::apply(required(update_id, "update_id")?).await
        }
        (Method::Get, "/v1/updates/{update_id}") => {
            provision::updates::status(required(update_id, "update_id")?).await
        }
        (Method::Get, "/v1/disks") => provision::disks::list().await,
        (Method::Post, "/v1/disk-wipes/preview") => provision::disks::preview(req).await,
        (Method::Post, "/v1/disk-wipes") => provision::disks::execute(req).await,
        (Method::Get, "/v1/config") => provision::config::get(installed),
        (Method::Get, "/v1/config/default") => provision::config::default().await,
        (Method::Get, "/v1/config/history") => provision::config::history(&query).await,
        (Method::Get, "/v1/config/snapshots/{update_id}") => {
            provision::config::snapshot(required(update_id, "update_id")?).await
        }
        (Method::Get, "/v1/rollback/history") => provision::config::rollback(&query).await,
        (Method::Post, "/v1/reset") => provision::power::factory_reset().await,
        (Method::Post, "/v1/power/reboot") => Ok(provision::power::reboot()),
        (Method::Post, "/v1/power/shutdown") => Ok(provision::power::shutdown()),
        _ => Err(ApiError::not_found("route not found")),
    }
}

/// Returns whether the system config file exists, matching daemon startup.
pub(crate) fn is_installed() -> bool {
    Path::new(CONFIG_PATH).exists()
}

pub(crate) fn not_installed() -> ApiError {
    ApiError::not_installed("Config not initialized: system has not been installed yet")
}

pub(crate) fn extract_author<T>(req: &Request<T>) -> String {
    req.headers()
        .get("x-client-fingerprint")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("unknown")
        .to_owned()
}

fn lookup<'a>(method_text: &str, path: &'a str) -> Result<(&'static Route, Params<'a>), ApiError> {
    let Some(method) = Method::parse(method_text) else {
        return Err(method_error(path));
    };

    match api::route::resolve(method, path) {
        Lookup::Found { route, params } => Ok((route, params)),
        Lookup::MethodNotAllowed => Err(ApiError::method_not_allowed("method not allowed")),
        Lookup::NotFound => Err(ApiError::not_found("route not found")),
    }
}

fn method_error(path: &str) -> ApiError {
    let known = [Method::Get, Method::Post, Method::Put, Method::Delete]
        .into_iter()
        .any(|candidate| matches!(api::route::resolve(candidate, path), Lookup::Found { .. }));

    if known {
        ApiError::method_not_allowed("method not allowed")
    } else {
        ApiError::not_found("route not found")
    }
}

fn query_for(pattern: &str, raw: Option<&str>) -> Result<Query, ApiError> {
    let allowed: &[&str] = match pattern {
        "/v1/config/history" | "/v1/rollback/history" => &["limit"],
        _ => &[],
    };

    Query::parse(raw, allowed)
}

const fn is_own_service(service: Service) -> bool {
    matches!(
        service,
        Service::Auth | Service::Provision | Service::Security | Service::Version
    )
}

fn required(value: Option<String>, name: &str) -> Result<String, ApiError> {
    value.ok_or_else(|| ApiError::internal(format!("missing path parameter: {name}")))
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use api::auth::{CsrState, PendingCsrs, SubmitCsrRequest};
    use api::error::Code;
    use api::provision::config::{History, Rollback};
    use api::provision::install::{PlanRequest, Request as InstallRequest};
    use api::provision::update::PrepareRequest;
    use api::route::{Method, Service};
    use hyper::StatusCode;
    use hyper::body::Bytes;
    use tokio::net::UnixStream;

    use super::*;

    #[test]
    fn lookup_rejects_unknown_and_unsupported_methods() {
        // ARRANGE / ACT
        let post_version = lookup("POST", "/v1/version");
        let unknown = lookup("GET", "/v1/unknown");
        let patch_known = lookup("PATCH", "/v1/version");
        let patch_unknown = lookup("PATCH", "/v1/unknown");

        // ASSERT
        assert_eq!(
            post_version.err().map(|error| error.code()),
            Some(Code::MethodNotAllowed)
        );
        assert_eq!(
            unknown.err().map(|error| error.code()),
            Some(Code::NotFound)
        );
        assert_eq!(
            patch_known.err().map(|error| error.code()),
            Some(Code::MethodNotAllowed)
        );
        assert_eq!(
            patch_unknown.err().map(|error| error.code()),
            Some(Code::NotFound)
        );
    }

    #[test]
    fn lookup_finds_own_routes_and_params() {
        // ARRANGE / ACT
        let (route, params) = lookup("GET", "/v1/updates/update-1").expect("update route");

        // ASSERT
        assert_eq!(route.method, Method::Get);
        assert_eq!(route.service, Service::Provision);
        assert_eq!(params.get("update_id"), Some("update-1"));
    }

    #[test]
    fn query_for_enforces_strict_allowed_keys() {
        // ARRANGE / ACT
        let limit = query_for("/v1/config/history", Some("limit=5"));
        let unknown = query_for("/v1/config/history", Some("other=1"));
        let unexpected = query_for("/v1/version", Some("service=kernel"));

        // ASSERT
        assert_eq!(limit.expect("limit query").get("limit"), Some("5"));
        assert_eq!(
            unknown.err().map(|error| error.code()),
            Some(Code::InvalidRequest)
        );
        assert_eq!(
            unexpected.err().map(|error| error.code()),
            Some(Code::InvalidRequest)
        );
    }

    #[test]
    fn only_auth_provision_security_version_services_belong_to_provisiond() {
        // ARRANGE / ACT / ASSERT
        assert!(is_own_service(Service::Auth));
        assert!(is_own_service(Service::Provision));
        assert!(is_own_service(Service::Security));
        assert!(is_own_service(Service::Version));
        assert!(!is_own_service(Service::Log));
        assert!(!is_own_service(Service::ServiceState));
        assert!(!is_own_service(Service::Vm));
    }

    #[test]
    fn extract_author_uses_header_or_unknown() {
        // ARRANGE
        let with_header = Request::builder()
            .header("x-client-fingerprint", "abc")
            .body(())
            .expect("request");
        let without_header = Request::builder().body(()).expect("request");

        // ACT
        let author = extract_author(&with_header);
        let default_author = extract_author(&without_header);

        // ASSERT
        assert_eq!(author, "abc");
        assert_eq!(default_author, "unknown");
    }

    async fn call(installed: bool, request: Request<Body>) -> (StatusCode, Vec<u8>) {
        let (client_stream, server_stream) = UnixStream::pair().expect("unix pair");
        let server = tokio::spawn(async move {
            let handler = move |req| handle_with_installed(req, installed);
            let _result = api_http::server::serve_connection(server_stream, handler).await;
        });
        let mut client = api_http::client::handshake(client_stream, Duration::from_secs(1))
            .await
            .expect("client handshake");
        let response = client.send(request).await.expect("api response");
        let status = response.status();
        let body = api_http::upload::read_body(response.into_body(), 0x0001_0000)
            .await
            .unwrap_or_default();
        server.abort();

        (status, body)
    }

    fn response_error(body: &[u8]) -> ApiError {
        serde_json::from_slice(body).expect("api error json")
    }

    async fn assert_error_request(installed: bool, request: Request<Body>, expected: Code) {
        let (status, body) = call(installed, request).await;
        assert_eq!(status.as_u16(), expected.http_status());
        assert_eq!(response_error(&body).code(), expected);
    }

    async fn assert_ok_request(
        installed: bool,
        request: Request<Body>,
        expected_status: StatusCode,
    ) -> Vec<u8> {
        let (status, body) = call(installed, request).await;
        assert_eq!(status, expected_status);

        body
    }

    #[tokio::test]
    async fn uninstalled_endpoints_return_not_installed_after_config_init() {
        // ARRANGE
        let _initialized = config::init();
        let config =
            api_http::client::empty_request(Method::Get, "/v1/config").expect("config request");
        let users =
            api_http::client::empty_request(Method::Get, "/v1/auth/users").expect("users request");
        let prepare = api_http::client::empty_request(Method::Post, "/v1/updates/prepare")
            .expect("prepare request");

        // ACT & ASSERT
        assert_error_request(false, config, Code::NotInstalled).await;
        assert_error_request(false, users, Code::NotInstalled).await;
        assert_error_request(false, prepare, Code::NotInstalled).await;
    }

    #[tokio::test]
    async fn route_query_and_body_validation_are_strict() {
        // ARRANGE
        let unknown =
            api_http::client::empty_request(Method::Get, "/v1/unknown").expect("unknown request");
        let wrong_method =
            api_http::client::empty_request(Method::Post, "/v1/version").expect("method request");
        let bad_limit =
            api_http::client::empty_request(Method::Get, "/v1/config/history?limit=abc")
                .expect("limit request");
        let bad_query = api_http::client::empty_request(Method::Get, "/v1/auth/csrs?extra=1")
            .expect("query request");
        let missing_snapshot =
            api_http::client::empty_request(Method::Get, "/v1/config/snapshots/update-absent")
                .expect("snapshot request");
        let wrong_content_type = api_http::client::raw_request(
            Method::Post,
            "/v1/install/plan",
            "text/plain",
            Body::Full(Bytes::from_static(b"{}")),
        )
        .expect("content type request");
        let bad_csr = api_http::client::json_request(
            Method::Post,
            "/v1/auth/csrs",
            &SubmitCsrRequest {
                csr_pem: "not a csr".to_owned(),
            },
        )
        .expect("csr request");
        let missing_csr = api_http::client::json_request(
            Method::Post,
            "/v1/install",
            &InstallRequest {
                force: false,
                config: "not toml".to_owned(),
                csr: String::new(),
                allow_system_disk: false,
            },
        )
        .expect("install request");

        // ACT & ASSERT
        assert_error_request(false, unknown, Code::NotFound).await;
        assert_error_request(false, wrong_method, Code::MethodNotAllowed).await;
        assert_error_request(false, bad_limit, Code::InvalidRequest).await;
        assert_error_request(false, bad_query, Code::InvalidRequest).await;
        assert_error_request(false, missing_snapshot, Code::NotFound).await;
        assert_error_request(false, wrong_content_type, Code::UnsupportedMediaType).await;
        assert_error_request(false, bad_csr, Code::InvalidRequest).await;
        assert_error_request(false, missing_csr, Code::InvalidRequest).await;
    }

    #[tokio::test]
    async fn install_and_update_validation_errors_are_invalid_request() {
        // ARRANGE
        let _initialized = config::init();
        let bad_plan = api_http::client::json_request(
            Method::Post,
            "/v1/install/plan",
            &PlanRequest {
                config: "not toml".to_owned(),
                force: false,
                allow_system_disk: false,
            },
        )
        .expect("plan request");
        let bad_install = api_http::client::json_request(
            Method::Post,
            "/v1/install",
            &InstallRequest {
                force: false,
                config: "not toml".to_owned(),
                csr: "csr".to_owned(),
                allow_system_disk: false,
            },
        )
        .expect("install request");
        let bad_prepare = api_http::client::json_request(
            Method::Post,
            "/v1/updates/prepare",
            &PrepareRequest {
                version: String::new(),
                config: Some("not toml".to_owned()),
                force: false,
                offline: false,
            },
        )
        .expect("prepare request");

        // ACT & ASSERT
        assert_error_request(true, bad_plan, Code::InvalidRequest).await;
        assert_error_request(true, bad_install, Code::InvalidRequest).await;
        assert_error_request(true, bad_prepare, Code::InvalidRequest).await;
    }

    #[tokio::test]
    async fn safe_payload_endpoints_return_typed_responses() {
        // ARRANGE
        let history = api_http::client::empty_request(Method::Get, "/v1/config/history?limit=0")
            .expect("history request");
        let rollback = api_http::client::empty_request(Method::Get, "/v1/rollback/history?limit=0")
            .expect("rollback request");
        let pending =
            api_http::client::empty_request(Method::Get, "/v1/auth/csrs").expect("pending request");
        let csr_status = api_http::client::empty_request(Method::Get, "/v1/auth/csrs/fp")
            .expect("csr status request");
        let ack = api_http::client::empty_request(Method::Post, "/v1/auth/enrollments/fp/ack")
            .expect("ack request");

        // ACT
        let history_body = assert_ok_request(false, history, StatusCode::OK).await;
        let rollback_body = assert_ok_request(false, rollback, StatusCode::OK).await;
        let pending_body = assert_ok_request(false, pending, StatusCode::OK).await;
        let status_body = assert_ok_request(false, csr_status, StatusCode::OK).await;
        let _ack = assert_ok_request(false, ack, StatusCode::NO_CONTENT).await;

        // ASSERT
        let _: History = serde_json::from_slice(&history_body).expect("history json");
        let _: Rollback = serde_json::from_slice(&rollback_body).expect("rollback json");
        let _: PendingCsrs = serde_json::from_slice(&pending_body).expect("pending json");
        let _: CsrState = serde_json::from_slice(&status_body).expect("csr status json");
    }
}
