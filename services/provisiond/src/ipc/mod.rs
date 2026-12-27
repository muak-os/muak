//! HTTP/2 JSON service implementations for provisiond.

pub(crate) mod auth;
pub(crate) mod checks;
pub(crate) mod inventory;
pub(crate) mod plan;
pub(crate) mod provision;
pub(crate) mod security;
pub(crate) mod version;

use std::path::Path;

use api::endpoint::Endpoint;
use api::error::ApiError;
use api::route::{Lookup, Service};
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
    let (route, params) = match api::route::resolve_request(req.method().as_str(), &path) {
        Lookup::Found { route, params } if is_own_service(route.service) => (route, params),
        Lookup::Found { .. } | Lookup::NotFound => {
            return Err(ApiError::not_found("route not found"));
        }
        Lookup::MethodNotAllowed => {
            return Err(ApiError::method_not_allowed("method not allowed"));
        }
    };
    let query = Query::parse(req.uri().query(), route.endpoint.allowed_query())?;
    let fingerprint = params
        .get("fingerprint")
        .map(api_http::query::parse_path_param)
        .transpose()?;
    let update_id = params
        .get("update_id")
        .map(api_http::query::parse_path_param)
        .transpose()?;

    match route.endpoint {
        Endpoint::AuthCsrSubmit => auth::csr::submit(req).await,
        Endpoint::AuthCsrStatus => auth::csr::status(&required(fingerprint, "fingerprint")?),
        Endpoint::AuthCsrList => auth::csr::list().await,
        Endpoint::AuthCsrApprove => {
            auth::csr::approve(&required(fingerprint, "fingerprint")?, req).await
        }
        Endpoint::AuthUserRevoke => auth::cert::revoke(&required(fingerprint, "fingerprint")?),
        Endpoint::AuthUserList => auth::users::list(installed),
        Endpoint::AuthEnrollmentAck => {
            auth::cert::ack(&required(fingerprint, "fingerprint")?).await
        }
        Endpoint::Security => security::get(),
        Endpoint::Version => version::get(),
        Endpoint::InstallPlan => provision::install::plan(req).await,
        Endpoint::Install => provision::install::run(req).await,
        Endpoint::UpdatePrepare => provision::updates::prepare(req, installed).await,
        Endpoint::UpdateApply => provision::updates::apply(required(update_id, "update_id")?).await,
        Endpoint::UpdateStatus => {
            provision::updates::status(required(update_id, "update_id")?).await
        }
        Endpoint::Disks => provision::disks::list().await,
        Endpoint::DiskWipePreview => provision::disks::preview(req).await,
        Endpoint::DiskWipe => provision::disks::execute(req).await,
        Endpoint::Config => provision::config::get(installed),
        Endpoint::ConfigDefault => provision::config::default().await,
        Endpoint::ConfigHistory => provision::config::history(&query).await,
        Endpoint::ConfigSnapshot => {
            provision::config::snapshot(required(update_id, "update_id")?).await
        }
        Endpoint::RollbackHistory => provision::config::rollback(&query).await,
        Endpoint::Reset => provision::power::factory_reset().await,
        Endpoint::PowerReboot => Ok(provision::power::reboot()),
        Endpoint::PowerShutdown => Ok(provision::power::shutdown()),
        Endpoint::Logs
        | Endpoint::LogsFollow
        | Endpoint::Services
        | Endpoint::VmCreate
        | Endpoint::VmStart
        | Endpoint::VmStop
        | Endpoint::VmDelete
        | Endpoint::VmGet
        | Endpoint::VmList
        | Endpoint::VmUpload
        | Endpoint::VmSerialLog => Err(ApiError::not_found("route not found")),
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
        .get(api_http::header::CLIENT_FINGERPRINT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("unknown")
        .to_owned()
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
    use api::endpoint::Endpoint;
    use api::error::Code;
    use api::provision::config::{History, Rollback};
    use api::provision::install::{PlanRequest, Request as InstallRequest};
    use api::provision::update::PrepareRequest;
    use api::route::{Lookup, Method, Service};
    use hyper::StatusCode;
    use hyper::body::Bytes;
    use hyper::header::HeaderValue;
    use tokio::net::UnixStream;

    use super::*;

    #[test]
    fn resolve_request_rejects_unknown_and_unsupported_methods() {
        // ARRANGE / ACT
        let post_version = api::route::resolve_request("POST", "/v1/version");
        let unknown = api::route::resolve_request("GET", "/v1/unknown");
        let patch_known = api::route::resolve_request("PATCH", "/v1/version");
        let patch_unknown = api::route::resolve_request("PATCH", "/v1/unknown");

        // ASSERT
        assert_eq!(post_version, Lookup::MethodNotAllowed);
        assert_eq!(unknown, Lookup::NotFound);
        assert_eq!(patch_known, Lookup::MethodNotAllowed);
        assert_eq!(patch_unknown, Lookup::NotFound);
    }

    #[test]
    fn resolve_request_finds_own_routes_and_params() {
        // ARRANGE / ACT
        let Lookup::Found { route, params } =
            api::route::resolve_request("GET", "/v1/updates/update-1")
        else {
            panic!("expected update route");
        };

        // ASSERT
        assert_eq!(route.endpoint, Endpoint::UpdateStatus);
        assert_eq!(route.method, Method::Get);
        assert_eq!(route.service, Service::Provision);
        assert_eq!(params.get("update_id"), Some("update-1"));
    }

    #[test]
    fn endpoint_query_metadata_enforces_strict_allowed_keys() {
        // ARRANGE / ACT
        let limit = Query::parse(Some("limit=5"), Endpoint::ConfigHistory.allowed_query());
        let unknown = Query::parse(Some("other=1"), Endpoint::ConfigHistory.allowed_query());
        let unexpected = Query::parse(Some("service=kernel"), Endpoint::Version.allowed_query());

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
    fn extract_author_uses_shared_header_or_unknown() {
        // ARRANGE
        let with_header = Request::builder()
            .header(api_http::header::CLIENT_FINGERPRINT, "abc")
            .body(())
            .expect("request");
        let legacy_header = Request::builder()
            .header("x-client-fingerprint", "legacy")
            .body(())
            .expect("request");
        let without_header = Request::builder().body(()).expect("request");

        // ACT
        let author = extract_author(&with_header);
        let legacy_author = extract_author(&legacy_header);
        let default_author = extract_author(&without_header);

        // ASSERT
        assert_eq!(author, "abc");
        assert_eq!(legacy_author, "unknown");
        assert_eq!(default_author, "unknown");
    }

    #[test]
    fn extract_author_falls_back_to_unknown_for_non_utf8_header() {
        // ARRANGE
        let non_utf8 = HeaderValue::from_bytes(b"\xff\xfe").expect("non-UTF8 header value");
        let request = Request::builder()
            .header(api_http::header::CLIENT_FINGERPRINT, non_utf8)
            .body(())
            .expect("request");

        // ACT
        let author = extract_author(&request);

        // ASSERT
        assert_eq!(author, "unknown");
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
