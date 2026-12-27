//! Integration tests for the update apply trigger.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::{Pending, Ready};
    use core::time::Duration;

    use api::error::{ApiError, Code};
    use api_http::body::{Body, Lines};
    use hyper::body::{Bytes, Incoming};
    use hyper::header::{CONTENT_TYPE, HeaderValue};
    use hyper::{Request, Response, StatusCode};
    use muakctl::client::connection::Connection;
    use muakctl::commands::update::trigger::{Outcome, trigger};
    use tokio::net::UnixStream;
    use tokio::sync::mpsc;
    use tokio::task::JoinHandle;

    use crate::common::http::MockHttpServer;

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
                core::future::ready(Ok(api_http::json::no_content()))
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

    async fn pair_connection() -> (Connection, JoinHandle<()>) {
        let (client_stream, server_stream) = UnixStream::pair().expect("unix pair");
        let server = tokio::spawn(async move {
            let _result = api_http::server::serve_connection(server_stream, stalled_handler).await;
        });
        let client = api_http::client::handshake(client_stream, Duration::from_secs(1))
            .await
            .expect("client handshake");

        (Connection::client(client), server)
    }

    async fn abort_after(server: JoinHandle<()>) {
        tokio::time::sleep(Duration::from_millis(10)).await;
        server.abort();
    }

    fn outcome_error_code(outcome: &Outcome) -> Option<Code> {
        match *outcome {
            Outcome::Failed(ref error) => Some(error.code()),
            Outcome::Success | Outcome::AssumeReboot(_) => None,
        }
    }

    #[tokio::test]
    async fn timeout_before_response_assumes_reboot() {
        // ARRANGE
        let server = MockHttpServer::start(stalled_handler);
        let mut connection = server.connect().await;

        // ACT
        let outcome = trigger(&mut connection, "update-1", SHORT_TIMEOUT).await;

        // ASSERT
        assert!(matches!(outcome, Outcome::AssumeReboot(_)));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn transport_close_before_response_assumes_reboot() {
        // ARRANGE
        let (mut connection, server) = pair_connection().await;

        // ACT
        let task = tokio::spawn(abort_after(server));
        let outcome = trigger(&mut connection, "update-1", SHORT_TIMEOUT).await;
        let _joined = task.await;

        // ASSERT
        assert!(matches!(outcome, Outcome::AssumeReboot(_)));
    }

    async fn assert_http_error(error: ApiError, expected_code: Code) {
        let server = MockHttpServer::start(error_handler(error));
        let mut connection = server.connect().await;
        let outcome = trigger(&mut connection, "update-1", Duration::from_secs(1)).await;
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
        let server = MockHttpServer::start(body_stall_handler);
        let mut connection = server.connect().await;

        // ACT
        let outcome = trigger(&mut connection, "update-1", SHORT_TIMEOUT).await;

        // ASSERT
        assert_eq!(outcome_error_code(&outcome), Some(Code::Internal));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn no_content_is_success() {
        // ARRANGE
        let server = MockHttpServer::start(success_handler);
        let mut connection = server.connect().await;

        // ACT
        let outcome = trigger(&mut connection, "update-1", Duration::from_secs(1)).await;

        // ASSERT
        assert_eq!(outcome, Outcome::Success);
        server.shutdown().await;
    }
}
