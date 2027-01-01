//! HTTP/2 JSON service implementations for authd.

pub(crate) mod auth;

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
        Lookup::Found { route, params } if route.service == Service::Auth => (route, params),
        Lookup::Found { .. } | Lookup::NotFound => {
            return Err(ApiError::not_found("route not found"));
        }
        Lookup::MethodNotAllowed => {
            return Err(ApiError::method_not_allowed("method not allowed"));
        }
    };
    let _query = Query::parse(req.uri().query(), route.endpoint.allowed_query())?;
    let fingerprint = params
        .get("fingerprint")
        .map(api_http::query::parse_path_param)
        .transpose()?;

    match route.endpoint {
        Endpoint::CsrSubmit => auth::csr::submit(req).await,
        Endpoint::CsrStatus => auth::csr::status(&required(fingerprint, "fingerprint")?),
        Endpoint::CsrList => auth::csr::list().await,
        Endpoint::CsrApprove => {
            auth::csr::approve(&required(fingerprint, "fingerprint")?, req).await
        }
        Endpoint::UserRevoke => auth::cert::revoke(&required(fingerprint, "fingerprint")?),
        Endpoint::UserList => auth::users::list(installed),
        Endpoint::EnrollmentAck => auth::cert::ack(&required(fingerprint, "fingerprint")?).await,
        Endpoint::Version
        | Endpoint::Logs
        | Endpoint::LogsFollow
        | Endpoint::Security
        | Endpoint::Services
        | Endpoint::InstallPlan
        | Endpoint::Install
        | Endpoint::UpdatePrepare
        | Endpoint::UpdateApply
        | Endpoint::UpdateStatus
        | Endpoint::Disks
        | Endpoint::DiskWipePreview
        | Endpoint::DiskWipe
        | Endpoint::Config
        | Endpoint::ConfigDefault
        | Endpoint::ConfigHistory
        | Endpoint::ConfigSnapshot
        | Endpoint::RollbackHistory
        | Endpoint::Reset
        | Endpoint::PowerReboot
        | Endpoint::PowerShutdown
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

fn required(value: Option<String>, name: &str) -> Result<String, ApiError> {
    value.ok_or_else(|| ApiError::internal(format!("missing path parameter: {name}")))
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use api::auth::{CsrState, PendingCsrs, SubmitCsrRequest};
    use api::error::Code;
    use api::route::Method;
    use api_http::client::Client;
    use hyper::StatusCode;
    use tokio::net::UnixStream;
    use tokio::task::JoinHandle;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(1);

    async fn connect(installed: bool) -> (Client, JoinHandle<()>) {
        let (client_stream, server_stream) = UnixStream::pair().expect("unix pair");
        let server = tokio::spawn(async move {
            let handler = move |req| handle_with_installed(req, installed);
            let _result = api_http::server::serve_connection(server_stream, handler).await;
        });
        let client = api_http::client::handshake(client_stream, TIMEOUT)
            .await
            .expect("client handshake");

        (client, server)
    }

    async fn send_error_request(client: &mut Client, request: Request<Body>) -> (u16, Code) {
        let response = client.send(request).await.expect("api response");
        let status = response.status().as_u16();
        let error = api_http::json::expect::<PendingCsrs>(response)
            .await
            .expect_err("expected error response");

        (status, error.code())
    }

    #[tokio::test]
    async fn uninstalled_users_list_returns_not_installed() {
        // ARRANGE
        let _initialized = config::init();
        let (mut client, server) = connect(false).await;
        let users =
            api_http::client::empty_request(Method::Get, "/v1/auth/users").expect("users request");

        // ACT
        let result = send_error_request(&mut client, users).await;

        // ASSERT
        assert_eq!(
            result,
            (Code::NotInstalled.http_status(), Code::NotInstalled)
        );
        server.abort();
    }

    #[tokio::test]
    async fn strict_query_and_csr_validation_are_invalid_request() {
        // ARRANGE
        let _initialized = config::init();
        let (mut client, server) = connect(false).await;
        let bad_query = api_http::client::empty_request(Method::Get, "/v1/auth/csrs?extra=1")
            .expect("query request");
        let bad_fingerprint =
            api_http::client::empty_request(Method::Get, "/v1/auth/csrs/not%20valid")
                .expect("fingerprint request");
        let bad_csr = api_http::client::json_request(
            Method::Post,
            "/v1/auth/csrs",
            &SubmitCsrRequest {
                csr_pem: "not a csr".to_owned(),
            },
        )
        .expect("csr request");

        // ACT
        let results = [
            send_error_request(&mut client, bad_query).await,
            send_error_request(&mut client, bad_fingerprint).await,
            send_error_request(&mut client, bad_csr).await,
        ];

        // ASSERT
        let expected = (Code::InvalidRequest.http_status(), Code::InvalidRequest);
        assert_eq!(results, [expected; 3]);
        server.abort();
    }

    #[tokio::test]
    async fn non_auth_routes_are_rejected() {
        // ARRANGE
        let _initialized = config::init();
        let (mut client, server) = connect(false).await;
        let version =
            api_http::client::empty_request(Method::Get, "/v1/version").expect("version request");
        let logs = api_http::client::empty_request(Method::Get, "/v1/logs").expect("logs request");
        let unknown =
            api_http::client::empty_request(Method::Get, "/v1/unknown").expect("unknown request");
        let wrong_method =
            api_http::client::empty_request(Method::Post, "/v1/version").expect("method request");

        // ACT
        let results = [
            send_error_request(&mut client, version).await,
            send_error_request(&mut client, logs).await,
            send_error_request(&mut client, unknown).await,
            send_error_request(&mut client, wrong_method).await,
        ];

        // ASSERT
        let not_found = (Code::NotFound.http_status(), Code::NotFound);
        assert_eq!(results[0], not_found);
        assert_eq!(results[1], not_found);
        assert_eq!(results[2], not_found);
        assert_eq!(
            results[3],
            (Code::MethodNotAllowed.http_status(), Code::MethodNotAllowed)
        );
        server.abort();
    }

    #[tokio::test]
    async fn safe_public_payload_endpoints_return_typed_responses() {
        // ARRANGE
        let (mut client, server) = connect(false).await;
        let pending =
            api_http::client::empty_request(Method::Get, "/v1/auth/csrs").expect("pending request");
        let csr_status = api_http::client::empty_request(Method::Get, "/v1/auth/csrs/fp")
            .expect("csr status request");
        let ack = api_http::client::empty_request(Method::Post, "/v1/auth/enrollments/fp/ack")
            .expect("ack request");

        // ACT
        let pending_response = client.send(pending).await.expect("pending response");
        let status_response = client.send(csr_status).await.expect("status response");
        let ack_response = client.send(ack).await.expect("ack response");

        // ASSERT
        assert_eq!(pending_response.status(), StatusCode::OK);
        let pending: PendingCsrs = api_http::json::expect(pending_response)
            .await
            .expect("pending json");
        assert_eq!(pending, PendingCsrs { csrs: Vec::new() });
        assert_eq!(status_response.status(), StatusCode::OK);
        let status: CsrState = api_http::json::expect(status_response)
            .await
            .expect("csr status json");
        assert_eq!(status, CsrState::NotFound);
        assert_eq!(ack_response.status(), StatusCode::NO_CONTENT);
        api_http::json::expect_empty(ack_response)
            .await
            .expect("ack response");
        server.abort();
    }
}
