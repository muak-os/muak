use core::time::Duration;

use api::error::{ApiError, Code};
use api::route::Method;
use tokio::time::Instant;

use crate::client::connection::Session;

/// Default timeout covering apply request headers and response body.
pub(crate) const APPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// Classification of the update trigger response.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TriggerOutcome {
    /// The apply endpoint returned a 2xx response.
    Success,
    /// The connection ended before a complete HTTP response arrived.
    AssumeReboot(String),
    /// The server returned a non-success HTTP API error.
    Failed(ApiError),
}

/// Sends the apply request and classifies the result by response receipt.
pub(crate) async fn trigger(
    session: &Session,
    update_id: &str,
    timeout: Duration,
) -> TriggerOutcome {
    let start = Instant::now();
    let remaining = || timeout.saturating_sub(start.elapsed());
    let path = format!("/v1/updates/{update_id}/apply");
    let request = match api_http::client::empty_request(Method::Post, &path) {
        Ok(request) => request,
        Err(error) => return TriggerOutcome::Failed(error),
    };

    let mut client = match tokio::time::timeout(remaining(), session.connect()).await {
        Err(_elapsed) => return TriggerOutcome::AssumeReboot("timed out".to_owned()),
        Ok(Err(error)) => return TriggerOutcome::AssumeReboot(format!("{error:#}")),
        Ok(Ok(client)) => client,
    };

    let response = match tokio::time::timeout(remaining(), client.send(request)).await {
        Err(_elapsed) => return TriggerOutcome::AssumeReboot("timed out".to_owned()),
        Ok(Err(error)) => return TriggerOutcome::AssumeReboot(transport_detail(&error)),
        Ok(Ok(response)) => response,
    };

    let status = response.status();
    let body = tokio::time::timeout(remaining(), api_http::expect_empty(response)).await;

    if status.is_success() {
        return match body {
            Ok(Ok(())) => TriggerOutcome::Success,
            Ok(Err(error)) => TriggerOutcome::Failed(error),
            Err(_elapsed) => TriggerOutcome::AssumeReboot("timed out".to_owned()),
        };
    }

    match body {
        Ok(Err(error)) => TriggerOutcome::Failed(error),
        Ok(Ok(())) => TriggerOutcome::Failed(status_error(status.as_u16())),
        Err(_elapsed) => TriggerOutcome::Failed(status_error(status.as_u16())),
    }
}

fn status_error(status: u16) -> ApiError {
    ApiError::new(Code::from_http_status(status), format!("HTTP {status}"))
}

fn transport_detail(error: &ApiError) -> String {
    if error.message().is_empty() {
        format!("{:?}", error.code())
    } else {
        format!("{:?}: {}", error.code(), error.message())
    }
}

/// Progress line shown when the trigger connection ended and the machine may be rebooting.
pub(crate) fn reboot_notice(detail: &str) -> String {
    format!("Update trigger connection ended ({detail}); the machine may be rebooting")
}

/// Error message for a trigger the server definitely rejected.
pub(crate) fn failure_message(error: &ApiError) -> String {
    let detail = transport_detail(error);

    format!("Update trigger failed ({detail})")
}

#[cfg(test)]
mod tests {
    use core::future::{Pending, Ready};
    use core::time::Duration;

    use api_http::Body;
    use api_http::body::Lines;
    use hyper::body::{Bytes, Incoming};
    use hyper::header::{CONTENT_TYPE, HeaderValue};
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tokio::net::UnixStream;
    use tokio::sync::mpsc;
    use tokio::task::JoinHandle;

    use super::*;

    const SHORT_TIMEOUT: Duration = Duration::from_millis(80);

    fn error_handler(
        error: ApiError,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> + Clone {
        move |request: Request<Incoming>| {
            let (parts, _body) = request.into_parts();
            let key = (parts.method.as_str(), parts.uri.path());

            match key {
                ("POST", "/v1/updates/update-1/apply") => core::future::ready(Err(error.clone())),
                (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
            }
        }
    }

    fn success_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let key = (parts.method.as_str(), parts.uri.path());

        match key {
            ("POST", "/v1/updates/update-1/apply") => {
                core::future::ready(Ok(api_http::no_content()))
            }
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    fn stalled_handler(_request: Request<Incoming>) -> Pending<Result<Response<Body>, ApiError>> {
        core::future::pending()
    }

    async fn hold_stall_sender(tx: mpsc::Sender<Bytes>) {
        tokio::time::sleep(Duration::from_secs(30)).await;
        drop(tx);
    }

    fn body_stall_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let key = (parts.method.as_str(), parts.uri.path());

        match key {
            ("POST", "/v1/updates/update-1/apply") => {
                let (tx, rx) = mpsc::channel(1);
                let _task = tokio::spawn(hold_stall_sender(tx));
                let mut response = Response::new(Body::Lines(Lines::new(rx)));
                *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
                response
                    .headers_mut()
                    .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

                core::future::ready(Ok(response))
            }
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    async fn pair_session() -> (Session, JoinHandle<()>) {
        let (client_stream, server_stream) = UnixStream::pair().expect("unix pair");
        let server = tokio::spawn(async move {
            let _result = api_http::server::serve_connection(server_stream, stalled_handler).await;
        });
        let client = api_http::client::handshake(client_stream, Duration::from_secs(1))
            .await
            .expect("client handshake");

        (Session::Client(client), server)
    }

    async fn abort_after(server: JoinHandle<()>) {
        tokio::time::sleep(Duration::from_millis(10)).await;
        server.abort();
    }

    fn outcome_error_code(outcome: &TriggerOutcome) -> Option<Code> {
        match *outcome {
            TriggerOutcome::Failed(ref error) => Some(error.code()),
            TriggerOutcome::Success | TriggerOutcome::AssumeReboot(_) => None,
        }
    }

    #[test]
    fn apply_timeout_is_ten_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(APPLY_TIMEOUT, Duration::from_secs(10));
    }

    #[tokio::test]
    async fn timeout_before_response_assumes_reboot() {
        // ARRANGE
        let server = MockHttpServer::start(stalled_handler).expect("start mock server");
        let session = Session::Client(server.connect().await.expect("connect mock server"));

        // ACT
        let outcome = trigger(&session, "update-1", SHORT_TIMEOUT).await;

        // ASSERT
        assert!(matches!(outcome, TriggerOutcome::AssumeReboot(_)));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn transport_close_before_response_assumes_reboot() {
        // ARRANGE
        let (session, server) = pair_session().await;

        // ACT
        let task = tokio::spawn(abort_after(server));
        let outcome = trigger(&session, "update-1", SHORT_TIMEOUT).await;
        let _joined = task.await;

        // ASSERT
        assert!(matches!(outcome, TriggerOutcome::AssumeReboot(_)));
    }

    async fn assert_http_error(error: ApiError, expected_code: Code) {
        let server = MockHttpServer::start(error_handler(error)).expect("start mock server");
        let session = Session::Client(server.connect().await.expect("connect mock server"));
        let outcome = trigger(&session, "update-1", Duration::from_secs(1)).await;
        assert_eq!(outcome_error_code(&outcome), Some(expected_code));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn http_errors_fail_with_api_error_codes_and_messages() {
        // ARRANGE / ACT / ASSERT
        assert_http_error(ApiError::internal("boom"), Code::Internal).await;
        assert_http_error(ApiError::unavailable("gone"), Code::Unavailable).await;
        assert_http_error(ApiError::timeout("slow"), Code::Timeout).await;
    }

    #[tokio::test]
    async fn body_stall_after_error_headers_stays_failed() {
        // ARRANGE
        let server = MockHttpServer::start(body_stall_handler).expect("start mock server");
        let session = Session::Client(server.connect().await.expect("connect mock server"));

        // ACT
        let outcome = trigger(&session, "update-1", SHORT_TIMEOUT).await;

        // ASSERT
        assert_eq!(outcome_error_code(&outcome), Some(Code::Internal));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn no_content_is_success() {
        // ARRANGE
        let server = MockHttpServer::start(success_handler).expect("start mock server");
        let session = Session::Client(server.connect().await.expect("connect mock server"));

        // ACT
        let outcome = trigger(&session, "update-1", Duration::from_secs(1)).await;

        // ASSERT
        assert_eq!(outcome, TriggerOutcome::Success);
        server.shutdown().await;
    }

    #[test]
    fn messages_carry_api_error_code_and_message() {
        // ARRANGE
        let error = ApiError::permission_denied("not allowed");
        let timeout = ApiError::timeout("");
        let fallback = status_error(503);

        // ACT
        let failed = failure_message(&error);
        let notice = reboot_notice(&transport_detail(&timeout));

        // ASSERT
        assert!(failed.contains("PermissionDenied"));
        assert!(failed.contains("not allowed"));
        assert!(notice.contains("rebooting"));
        assert!(notice.contains("Timeout"));
        assert_eq!(fallback.code(), Code::Unavailable);
        assert_eq!(fallback.message(), "HTTP 503");
    }
}
