//! Integration tests for HTTP/2 JSON transport, client, server, and limits.

mod common;

#[cfg(test)]
mod tests {

    use core::pin::Pin;
    use core::task::{Context, Poll};
    use core::time::Duration;
    use std::io::Result as IoResult;
    use std::path::PathBuf;

    use api::error::{ApiError, Code};
    use api::route::Method;
    use api_http::body::{Body, File, Lines};
    use api_http::client::Client;
    use api_http::ndjson::{self, JsonLines};
    use api_http::query::Query;
    use api_http::{MAX_ERROR_BODY, MAX_JSON_BODY, json};
    use hyper::body::{Bytes, Incoming};
    use hyper::header::{CONTENT_TYPE, HeaderValue};
    use hyper::{Request, Response, StatusCode};
    use serde::{Deserialize, Serialize};
    use serde_json::Value;
    use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt as _, ReadBuf};
    use tokio::net::UnixStream;
    use tokio::sync::mpsc;
    use tokio::sync::mpsc::UnboundedSender;
    use tokio::time::Instant;

    use crate::common::{self, TestServer};

    struct StalledIo;

    impl AsyncRead for StalledIo {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            _buf: &mut ReadBuf<'_>,
        ) -> Poll<IoResult<()>> {
            Poll::Pending
        }
    }

    impl AsyncWrite for StalledIo {
        fn poll_write(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            _buf: &[u8],
        ) -> Poll<IoResult<usize>> {
            Poll::Pending
        }

        fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<IoResult<()>> {
            Poll::Pending
        }

        fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<IoResult<()>> {
            Poll::Pending
        }
    }

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    #[serde(deny_unknown_fields)]
    struct Payload {
        value: u32,
    }

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    struct Reply {
        message: String,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct Line {
        message: String,
    }

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    struct UploadResult {
        content_type: String,
        length: usize,
        body: String,
    }

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    struct QueryValue {
        value: String,
    }

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    struct PathValue {
        id: String,
    }

    async fn echo_json(req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let payload: Payload = json::read(req).await?;

        json::response(
            StatusCode::CREATED,
            &Reply {
                message: format!("got {}", payload.value),
            },
        )
    }

    async fn upload_handler(req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let content_type = req
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let bytes = api_http::upload::read_body(req.into_body(), 32).await?;
        let body = String::from_utf8_lossy(&bytes).into_owned();

        json::response(
            StatusCode::OK,
            &UploadResult {
                content_type,
                length: bytes.len(),
                body,
            },
        )
    }

    async fn echo_request_body(req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let mut response = Response::new(Body::Incoming(req.into_body()));
        response.headers_mut().insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        );

        Ok(response)
    }

    async fn fail_not_found(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        Err(ApiError::not_found("missing"))
    }

    async fn fail_permission(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        Err(ApiError::permission_denied("denied"))
    }

    async fn fail_invalid(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        Err(ApiError::invalid_request("bad input"))
    }

    async fn fail_internal(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        Err(ApiError::internal("boom"))
    }

    async fn malformed_error(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let response = Response::builder()
            .status(StatusCode::SERVICE_UNAVAILABLE)
            .body(Body::Full(Bytes::from_static(b"oops")))
            .unwrap();

        Ok(response)
    }

    async fn bounded_error_body(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            let large = Bytes::from(vec![b'x'; MAX_ERROR_BODY + 1024]);
            let _sent = tx.send(large).await;
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let response = Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .body(Body::Lines(Lines::new(rx)))
            .unwrap();

        Ok(response)
    }

    async fn stall_body_json(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            drop(tx);
        });
        let mut response = Response::new(Body::Lines(Lines::new(rx)));
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        Ok(response)
    }

    async fn stall_error_body(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            drop(tx);
        });
        let mut response = Response::new(Body::Lines(Lines::new(rx)));
        *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;

        Ok(response)
    }

    async fn slow_headers(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        tokio::time::sleep(Duration::from_millis(200)).await;

        json::response(
            StatusCode::OK,
            &Reply {
                message: "late".to_owned(),
            },
        )
    }

    async fn delayed_reply(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        tokio::time::sleep(Duration::from_millis(1500)).await;

        json::response(
            StatusCode::OK,
            &Reply {
                message: "delayed".to_owned(),
            },
        )
    }

    async fn no_content_handler(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        Ok(json::no_content())
    }

    async fn accepted_handler(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let mut response = Response::new(Body::Empty);
        *response.status_mut() = StatusCode::ACCEPTED;

        Ok(response)
    }

    async fn json_ok_handler(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        json::response(
            StatusCode::OK,
            &Reply {
                message: "ok".to_owned(),
            },
        )
    }

    async fn invalid_json_success(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let mut response = Response::new(Body::Full(Bytes::from_static(b"{bad")));
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        Ok(response)
    }

    async fn ndjson_split(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let (tx, rx) = mpsc::channel(4);
        tokio::spawn(async move {
            let _sent = tx.send(Bytes::from_static(b"{\"message\":")).await;
            let _sent = tx
                .send(Bytes::from_static(b"\"stream\"}\n{\"message\":\"second\"}"))
                .await;
        });

        Ok(ndjson::response(rx))
    }

    async fn ndjson_trailing(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let (tx, rx) = mpsc::channel(2);
        tokio::spawn(async move {
            let _sent = tx
                .send(Bytes::from_static(b"{\"message\":\"a\"}\n\n"))
                .await;
        });

        Ok(ndjson::response(rx))
    }

    async fn ndjson_empty(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let (tx, rx) = mpsc::channel(1);
        drop(tx);

        Ok(ndjson::response(rx))
    }

    async fn ndjson_malformed(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let (tx, rx) = mpsc::channel(2);
        tokio::spawn(async move {
            let _sent = tx
                .send(Bytes::from_static(b"{\"message\":\"ok\"}\nnot-json\n"))
                .await;
        });

        Ok(ndjson::response(rx))
    }

    async fn ndjson_multiline(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let (tx, rx) = mpsc::channel(2);
        tokio::spawn(async move {
            let _sent = tx
                .send(Bytes::from_static(
                    b"{\"message\":\"first\"}\n\n{\"message\":\"second\"}\nnot-json",
                ))
                .await;
        });

        Ok(ndjson::response(rx))
    }

    async fn ndjson_raw_lines(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let (tx, rx) = mpsc::channel(3);
        tokio::spawn(async move {
            let _sent = tx
                .send(Bytes::from_static(
                    b"{\"message\":\"first\"}\r\n\n{\"message\":\"second\"}",
                ))
                .await;
        });

        Ok(ndjson::response(rx))
    }

    async fn ndjson_invalid_utf8(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            let _sent = tx.send(Bytes::from_static(b"\xff\n")).await;
        });

        Ok(ndjson::response(rx))
    }

    async fn ndjson_wrong_type(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        json::response(
            StatusCode::OK,
            &Reply {
                message: "not ndjson".to_owned(),
            },
        )
    }

    async fn ndjson_error(_req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        Err(ApiError::not_found("none"))
    }

    async fn query_handler(req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let query = Query::parse(req.uri().query(), &["service"])?;
        let value = query.get("service").unwrap_or_default().to_owned();

        json::response(StatusCode::OK, &QueryValue { value })
    }

    async fn path_handler(req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let raw = req.uri().path().strip_prefix("/item/").unwrap_or_default();
        let id = api_http::query::parse_path_param(raw)?;

        json::response(StatusCode::OK, &PathValue { id })
    }

    async fn forward_to_backend(
        req: Request<Incoming>,
        path: PathBuf,
    ) -> Result<Response<Body>, ApiError> {
        let mut backend = api_http::client::connect_unix(&path, Duration::from_secs(2)).await?;
        let request = api_http::client::raw_request(
            Method::Post,
            "/backend",
            "application/octet-stream",
            Body::Incoming(req.into_body()),
        )?;
        let response = backend.send(request).await?;
        let status = response.status();
        let content_type = response.headers().get(CONTENT_TYPE).cloned();
        let body = response.into_body();
        let mut proxy_response = Response::new(Body::Incoming(body));
        *proxy_response.status_mut() = status;
        if let Some(content_type) = content_type {
            proxy_response
                .headers_mut()
                .insert(CONTENT_TYPE, content_type);
        }

        Ok(proxy_response)
    }

    async fn drain_request(started_tx: UnboundedSender<()>) -> Result<Response<Body>, ApiError> {
        let _sent = started_tx.send(());
        tokio::time::sleep(Duration::from_millis(100)).await;

        json::response(
            StatusCode::OK,
            &Reply {
                message: "drained".to_owned(),
            },
        )
    }

    async fn call_error(
        client: &mut Client,
        request: Request<Body>,
        timeout: Duration,
    ) -> ApiError {
        client
            .call::<Value>(request, timeout)
            .await
            .expect_err("request should fail")
    }

    async fn call_reply(mut client: Client, request: Request<Body>) -> Result<Reply, ApiError> {
        client.call(request, Duration::from_secs(2)).await
    }

    async fn assert_invalid_json_bodies(client: &mut Client) {
        let bodies: [&[u8]; 3] = [
            br#"{"value":"#,
            br#"{"value":1,"extra":2}"#,
            br#"{"value":"text"}"#,
        ];

        for bytes in bodies {
            let request = api_http::client::raw_request(
                Method::Post,
                "/v1/test",
                "application/json",
                Body::Full(Bytes::from_static(bytes)),
            )
            .unwrap();
            let error = call_error(client, request, Duration::from_secs(2)).await;
            assert_eq!(error.code(), Code::InvalidRequest);
            assert_eq!(error.code().http_status(), 400);
        }
    }

    async fn assert_query_rejections(client: &mut Client) {
        let paths = [
            "/q?other=x",
            "/q?service=a&service=b",
            "/q?service=%ZZ",
            "/q?service=%",
            "/q?service=%2",
            "/q?service=%FF",
        ];

        for path in paths {
            let request = api_http::client::empty_request(Method::Get, path).unwrap();
            let response = client.send(request).await.unwrap();
            let status = response.status();
            let bytes = api_http::upload::read_body(response.into_body(), 1024)
                .await
                .unwrap();
            let error: ApiError = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(error.code(), Code::InvalidRequest);
        }
    }

    async fn assert_query_decodes(client: &mut Client) {
        let cases = [
            ("/q?service=a+b", "a+b"),
            ("/q?service=%E2%82%AC", "€"),
            ("/q?%73ervice=decoded", "decoded"),
            ("/q?service", ""),
            ("/q", ""),
            ("/q?", ""),
        ];

        for (path, expected) in cases {
            let request = api_http::client::empty_request(Method::Get, path).unwrap();
            let value: QueryValue = client.call(request, Duration::from_secs(2)).await.unwrap();
            assert_eq!(value.value, expected);
        }
    }

    async fn assert_valid_path_tokens(client: &mut Client) {
        let valid = [
            ("/item/abc.DEF_1:2-3", "abc.DEF_1:2-3"),
            ("/item/%41bc", "Abc"),
            ("/item/vm-01", "vm-01"),
        ];

        for (path, expected) in valid {
            let request = api_http::client::empty_request(Method::Get, path).unwrap();
            let value: PathValue = client.call(request, Duration::from_secs(2)).await.unwrap();
            assert_eq!(value.id, expected);
        }
    }

    async fn assert_invalid_path_tokens(client: &mut Client) {
        let invalid = [
            "/item/a%2Fb",
            "/item/a%2fb",
            "/item/%ZZ",
            "/item/%",
            "/item/%FF",
            "/item/a+b",
            "/item/",
        ];

        for path in invalid {
            let request = api_http::client::empty_request(Method::Get, path).unwrap();
            let error = call_error(client, request, Duration::from_secs(2)).await;
            assert_eq!(error.code(), Code::InvalidRequest);
        }
    }

    fn report_error(tx: &UnboundedSender<String>, message: &str) {
        let _sent = tx.send(message.to_owned());
    }

    fn error_reporter(tx: UnboundedSender<String>) -> impl Fn(&str) + Send + Sync + 'static {
        move |message| {
            report_error(&tx, message);
        }
    }

    async fn wait_closed(client: &Client) {
        let start = Instant::now();

        while client.is_ready() {
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "connection should close"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[test]
    fn api_error_and_body_expose_variants_and_constructors() {
        // ARRANGE
        let code = Code::NotFound;
        let error = ApiError::new(code, "missing");
        let body = Body::Empty;

        // ACT
        let status = error.code().http_status();

        // ASSERT
        assert_eq!(error.message(), "missing");
        assert_eq!(status, 404);
        assert!(matches!(body, Body::Empty));
    }

    #[tokio::test]
    async fn accepted_empty_response_and_expect_empty_round_trip() {
        // ARRANGE
        let server = TestServer::start(accepted_handler).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/empty").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let status = response.status();
        let result = json::expect_empty(response).await;

        // ASSERT
        assert_eq!(status, StatusCode::ACCEPTED);
        result.unwrap();
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn json_round_trip_over_unix_socket() {
        // ARRANGE
        let server = TestServer::start(echo_json).await;
        let mut client = common::connect(server.path()).await;
        let payload = Payload { value: 7_u32 };
        let request = api_http::client::json_request(Method::Post, "/v1/test", &payload).unwrap();

        // ACT
        let reply: Reply = client.call(request, Duration::from_secs(2)).await.unwrap();

        // ASSERT
        assert_eq!(reply.message, "got 7");
        drop(client);
        server.stop().await.unwrap();
    }

    #[tokio::test]
    async fn read_json_rejects_missing_and_wrong_content_type() {
        // ARRANGE
        let server = TestServer::start(echo_json).await;
        let mut client = common::connect(server.path()).await;
        let missing = api_http::client::empty_request(Method::Post, "/v1/test").unwrap();
        let wrong = api_http::client::raw_request(
            Method::Post,
            "/v1/test",
            "text/plain",
            Body::Full(Bytes::from_static(br#"{"value":1}"#)),
        )
        .unwrap();

        // ACT
        let missing_error = call_error(&mut client, missing, Duration::from_secs(2)).await;
        let wrong_error = call_error(&mut client, wrong, Duration::from_secs(2)).await;

        // ASSERT
        assert_eq!(missing_error.code(), Code::UnsupportedMediaType);
        assert_eq!(missing_error.code().http_status(), 415);
        assert_eq!(wrong_error.code(), Code::UnsupportedMediaType);
        assert_eq!(wrong_error.code().http_status(), 415);
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn read_json_accepts_content_type_parameters() {
        // ARRANGE
        let server = TestServer::start(echo_json).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::raw_request(
            Method::Post,
            "/v1/test",
            "application/json; charset=utf-8",
            Body::Full(Bytes::from_static(br#"{"value":7}"#)),
        )
        .unwrap();

        // ACT
        let reply: Reply = client.call(request, Duration::from_secs(2)).await.unwrap();

        // ASSERT
        assert_eq!(reply.message, "got 7");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn read_json_rejects_malformed_unknown_and_wrong_types() {
        // ARRANGE
        let server = TestServer::start(echo_json).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        assert_invalid_json_bodies(&mut client).await;

        // ASSERT
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn read_json_rejects_body_over_max_json_body() {
        // ARRANGE
        let server = TestServer::start(echo_json).await;
        let mut client = common::connect(server.path()).await;
        let oversized = vec![b' '; MAX_JSON_BODY + 1];
        let request = api_http::client::raw_request(
            Method::Post,
            "/v1/test",
            "application/json",
            Body::Full(Bytes::from(oversized)),
        )
        .unwrap();

        // ACT
        let error = call_error(&mut client, request, Duration::from_secs(10)).await;

        // ASSERT
        assert_eq!(error.code(), Code::RequestTooLarge);
        assert_eq!(error.code().http_status(), 413);
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn error_response_carries_exact_json_and_status() {
        // ARRANGE
        let server = TestServer::start(fail_not_found).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/missing").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let status = response.status();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = api_http::upload::read_body(response.into_body(), 1024)
            .await
            .unwrap();

        // ASSERT
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(
            String::from_utf8(body).unwrap(),
            r#"{"code":"not_found","message":"missing"}"#
        );
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn client_decodes_valid_json_error_response() {
        // ARRANGE
        let server = TestServer::start(fail_invalid).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/invalid").unwrap();

        // ACT
        let error = call_error(&mut client, request, Duration::from_secs(2)).await;

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
        assert_eq!(error.message(), "bad input");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn client_falls_back_on_malformed_error_body() {
        // ARRANGE
        let server = TestServer::start(malformed_error).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/malformed").unwrap();

        // ACT
        let error = call_error(&mut client, request, Duration::from_secs(2)).await;

        // ASSERT
        assert_eq!(error.code(), Code::Unavailable);
        assert_eq!(error.message(), "Service Unavailable");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn client_bounds_error_body_reads() {
        // ARRANGE
        let server = TestServer::start(bounded_error_body).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/huge-error").unwrap();

        // ACT
        let error = call_error(&mut client, request, Duration::from_millis(500)).await;

        // ASSERT
        assert_eq!(error.code(), Code::Internal);
        assert_eq!(error.message(), "Internal Server Error");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn call_empty_decodes_error_response() {
        // ARRANGE
        let server = TestServer::start(fail_permission).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/denied").unwrap();

        // ACT
        let error = client
            .call_empty(request, Duration::from_secs(2))
            .await
            .expect_err("request should fail");

        // ASSERT
        assert_eq!(error.code(), Code::PermissionDenied);
        assert_eq!(error.message(), "denied");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn call_empty_accepts_no_content_and_ignores_success_body() {
        // ARRANGE
        let no_content_server = TestServer::start(no_content_handler).await;
        let mut no_content_client = common::connect(no_content_server.path()).await;
        let json_server = TestServer::start(json_ok_handler).await;
        let mut json_client = common::connect(json_server.path()).await;
        let no_content_request =
            api_http::client::empty_request(Method::Delete, "/v1/item").unwrap();
        let json_request = api_http::client::empty_request(Method::Get, "/v1/item").unwrap();

        // ACT
        let no_content = no_content_client
            .call_empty(no_content_request, Duration::from_secs(2))
            .await;
        let json = json_client
            .call_empty(json_request, Duration::from_secs(2))
            .await;

        // ASSERT
        no_content.unwrap();
        json.unwrap();
        drop(no_content_client);
        drop(json_client);
        no_content_server.abort().await;
        json_server.abort().await;
    }

    #[tokio::test]
    async fn expect_json_rejects_malformed_success_body() {
        // ARRANGE
        let server = TestServer::start(invalid_json_success).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/bad").unwrap();

        // ACT
        let error = call_error(&mut client, request, Duration::from_secs(2)).await;

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn query_rejections_return_400_json_errors() {
        // ARRANGE
        let server = TestServer::start(query_handler).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        assert_query_rejections(&mut client).await;

        // ASSERT
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn query_decodes_values_and_keeps_plus_literal() {
        // ARRANGE
        let server = TestServer::start(query_handler).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        assert_query_decodes(&mut client).await;

        // ASSERT
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn path_tokens_decode_and_reject_invalid_values() {
        // ARRANGE
        let server = TestServer::start(path_handler).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        assert_valid_path_tokens(&mut client).await;
        assert_invalid_path_tokens(&mut client).await;

        // ASSERT
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn ndjson_stream_framing_handles_partial_lines_and_no_trailing_newline() {
        // ARRANGE
        let server = TestServer::start(ndjson_split).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/events").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let status = response.status();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let mut lines: JsonLines = ndjson::expect(response).await.unwrap();
        let first: Line = lines.next().await.unwrap().unwrap();
        let second: Line = lines.next().await.unwrap().unwrap();
        let end: Option<Line> = lines.next().await.unwrap();

        // ASSERT
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("application/x-ndjson"));
        assert_eq!(first.message, "stream");
        assert_eq!(second.message, "second");
        assert!(end.is_none());
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn json_lines_skips_empty_trailing_lines() {
        // ARRANGE
        let server = TestServer::start(ndjson_trailing).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/events").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let mut lines = ndjson::expect(response).await.unwrap();
        let first: Line = lines.next().await.unwrap().unwrap();
        let end: Option<Line> = lines.next().await.unwrap();

        // ASSERT
        assert_eq!(first.message, "a");
        assert!(end.is_none());
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn json_lines_empty_body_returns_none() {
        // ARRANGE
        let server = TestServer::start(ndjson_empty).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/events").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let mut lines = ndjson::expect(response).await.unwrap();
        let end: Option<Line> = lines.next().await.unwrap();

        // ASSERT
        assert!(end.is_none());
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn json_lines_reports_malformed_line_context() {
        // ARRANGE
        let server = TestServer::start(ndjson_malformed).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/events").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let mut lines = ndjson::expect(response).await.unwrap();
        let first: Line = lines.next().await.unwrap().unwrap();
        let error = lines
            .next::<Line>()
            .await
            .expect_err("malformed line should fail");

        // ASSERT
        assert_eq!(first.message, "ok");
        assert_eq!(error.code(), Code::Internal);
        assert!(error.message().contains("line 2"));
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn json_lines_preserves_numbering_across_empty_lines() {
        // ARRANGE
        let server = TestServer::start(ndjson_multiline).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/events").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let mut lines = ndjson::expect(response).await.unwrap();
        let first: Line = lines.next().await.unwrap().unwrap();
        let second: Line = lines.next().await.unwrap().unwrap();
        let error = lines
            .next::<Line>()
            .await
            .expect_err("malformed trailing line should fail");

        // ASSERT
        assert_eq!(first.message, "first");
        assert_eq!(second.message, "second");
        assert_eq!(error.code(), Code::Internal);
        assert!(error.message().contains("line 4"));
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn json_lines_raw_preserves_crlf_and_eof_lines_without_parsing() {
        // ARRANGE
        let server = TestServer::start(ndjson_raw_lines).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/events").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let mut lines = ndjson::expect(response).await.unwrap();
        let first = lines.next_raw().await.unwrap();
        let second = lines.next_raw().await.unwrap();
        let end = lines.next_raw().await.unwrap();

        // ASSERT
        assert_eq!(first.as_deref(), Some("{\"message\":\"first\"}\r"));
        assert_eq!(second.as_deref(), Some("{\"message\":\"second\"}"));
        assert!(end.is_none());
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn json_lines_raw_rejects_invalid_utf8() {
        // ARRANGE
        let server = TestServer::start(ndjson_invalid_utf8).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/events").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let mut lines = ndjson::expect(response).await.unwrap();
        let error = lines.next_raw().await.expect_err("invalid UTF-8 must fail");

        // ASSERT
        assert_eq!(error.code(), Code::Internal);
        assert!(error.message().contains("invalid UTF-8"), "{error}");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn expect_ndjson_rejects_wrong_content_type_with_internal_error() {
        // ARRANGE
        let server = TestServer::start(ndjson_wrong_type).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/events").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let error = ndjson::expect(response)
            .await
            .err()
            .expect("wrong content type should fail");

        // ASSERT
        assert_eq!(error.code(), Code::Internal);
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn expect_ndjson_decodes_non_success_error() {
        // ARRANGE
        let server = TestServer::start(ndjson_error).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/events").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let error = ndjson::expect(response)
            .await
            .err()
            .expect("error response should fail");

        // ASSERT
        assert_eq!(error.code(), Code::NotFound);
        assert_eq!(error.message(), "none");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn raw_upload_accepts_full_and_file_bodies() {
        // ARRANGE
        let server = TestServer::start(upload_handler).await;
        let mut client = common::connect(server.path()).await;
        let full_request = api_http::client::raw_request(
            Method::Put,
            "/upload",
            "application/octet-stream",
            Body::Full(Bytes::from_static(b"payload")),
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.bin");
        std::fs::write(&path, b"from-file").unwrap();
        let file_body = Body::File(File::open(&path).unwrap());
        let file_request = api_http::client::raw_request(
            Method::Put,
            "/upload",
            "application/octet-stream",
            file_body,
        )
        .unwrap();

        // ACT
        let full: UploadResult = client
            .call(full_request, Duration::from_secs(2))
            .await
            .unwrap();
        let file: UploadResult = client
            .call(file_request, Duration::from_secs(2))
            .await
            .unwrap();

        // ASSERT
        assert_eq!(full.content_type, "application/octet-stream");
        assert_eq!(full.length, 7);
        assert_eq!(full.body, "payload");
        assert_eq!(file.length, 9);
        assert_eq!(file.body, "from-file");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn read_body_over_limit_returns_413_without_partial_payload() {
        // ARRANGE
        let server = TestServer::start(upload_handler).await;
        let mut client = common::connect(server.path()).await;
        let oversized = vec![b'x'; 33];
        let request = api_http::client::raw_request(
            Method::Put,
            "/upload",
            "application/octet-stream",
            Body::Full(Bytes::from(oversized)),
        )
        .unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let status = response.status();
        let body = api_http::upload::read_body(response.into_body(), 1024)
            .await
            .unwrap();
        let error: ApiError = serde_json::from_slice(&body).unwrap();

        // ASSERT
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(error.code(), Code::RequestTooLarge);
        let text = String::from_utf8(body).unwrap();
        assert!(!text.contains("xxxxxxxx"));
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn proxy_passthrough_streams_incoming_bodies() {
        // ARRANGE
        let backend = TestServer::start(echo_request_body).await;
        let backend_path = backend.path().to_path_buf();
        let proxy =
            TestServer::start(move |request| forward_to_backend(request, backend_path.clone()))
                .await;
        let mut client = common::connect(proxy.path()).await;
        let request = api_http::client::raw_request(
            Method::Put,
            "/proxy",
            "application/octet-stream",
            Body::Full(Bytes::from_static(b"proxy payload")),
        )
        .unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let bytes = api_http::upload::read_body(response.into_body(), 1024)
            .await
            .unwrap();

        // ASSERT
        assert_eq!(bytes, b"proxy payload");
        drop(client);
        proxy.abort().await;
        backend.abort().await;
    }

    #[tokio::test]
    async fn handler_error_becomes_json_error_response() {
        // ARRANGE
        let server = TestServer::start(fail_internal).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/fail").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let status = response.status();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = api_http::upload::read_body(response.into_body(), 1024)
            .await
            .unwrap();

        // ASSERT
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(
            String::from_utf8(body).unwrap(),
            r#"{"code":"internal","message":"boom"}"#
        );
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn connect_unix_maps_missing_socket_to_unavailable() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.sock");

        // ACT
        let error = api_http::client::connect_unix(&path, Duration::from_secs(1))
            .await
            .err()
            .expect("missing socket should fail");

        // ASSERT
        assert_eq!(error.code(), Code::Unavailable);
    }

    #[tokio::test]
    async fn send_after_connection_close_is_unavailable_and_reconnect_works() {
        // ARRANGE
        let first_server = TestServer::start(json_ok_handler).await;
        let mut client = common::connect(first_server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/ok").unwrap();
        let initial: Reply = client.call(request, Duration::from_secs(2)).await.unwrap();
        first_server.abort().await;

        // ACT
        wait_closed(&client).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/ok").unwrap();
        let error = call_error(&mut client, request, Duration::from_secs(1)).await;
        let second_server = TestServer::start(json_ok_handler).await;
        let mut reconnected = common::connect(second_server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/ok").unwrap();
        let reconnected_reply: Reply = reconnected
            .call(request, Duration::from_secs(2))
            .await
            .unwrap();

        // ASSERT
        assert_eq!(initial.message, "ok");
        assert!(!client.is_ready());
        assert_eq!(error.code(), Code::Unavailable);
        assert_eq!(reconnected_reply.message, "ok");
        drop(reconnected);
        second_server.abort().await;
    }

    #[tokio::test]
    async fn call_times_out_waiting_for_headers() {
        // ARRANGE
        let server = TestServer::start(slow_headers).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/slow").unwrap();

        // ACT
        let error = call_error(&mut client, request, Duration::from_millis(50)).await;

        // ASSERT
        assert_eq!(error.code(), Code::Timeout);
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn call_times_out_on_stalled_body_after_headers() {
        // ARRANGE
        let server = TestServer::start(stall_body_json).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/stall").unwrap();

        // ACT
        let error = call_error(&mut client, request, Duration::from_millis(100)).await;

        // ASSERT
        assert_eq!(error.code(), Code::Timeout);
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn call_empty_times_out_on_stalled_error_body() {
        // ARRANGE
        let server = TestServer::start(stall_error_body).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/stall").unwrap();

        // ACT
        let error = client
            .call_empty(request, Duration::from_millis(100))
            .await
            .expect_err("stalled error body should time out");

        // ASSERT
        assert_eq!(error.code(), Code::Timeout);
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn explicit_stream_timeout_aborts_stalled_body() {
        // ARRANGE
        let server = TestServer::start(stall_body_json).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/stall").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let result =
            tokio::time::timeout(Duration::from_millis(100), json::expect::<Reply>(response)).await;

        // ASSERT
        result.expect_err("stream should time out");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn serve_unix_reports_connection_errors_to_callback() {
        // ARRANGE
        let (error_tx, mut error_rx) = mpsc::unbounded_channel::<String>();
        let server = TestServer::start_with(json_ok_handler, error_reporter(error_tx)).await;
        let mut stream = UnixStream::connect(server.path()).await.unwrap();
        stream.write_all(b"not an h2 preface").await.unwrap();
        drop(stream);

        // ACT
        let message = tokio::time::timeout(Duration::from_secs(2), error_rx.recv())
            .await
            .expect("on_error should be called")
            .expect("error message should be sent");

        // ASSERT
        assert!(message.contains("connection failed"));
        server.abort().await;
    }

    #[tokio::test]
    async fn serve_unix_drains_in_flight_connections_on_shutdown() {
        // ARRANGE
        let (started_tx, mut started_rx) = mpsc::unbounded_channel::<()>();
        let handler = move |_req: Request<Incoming>| drain_request(started_tx.clone());
        let mut server = TestServer::start(handler).await;
        let client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/slow").unwrap();
        let call = tokio::spawn(call_reply(client, request));
        tokio::time::timeout(Duration::from_secs(2), started_rx.recv())
            .await
            .expect("handler should start")
            .expect("started signal should be sent");

        // ACT
        server.trigger_shutdown();
        let reply = call.await.unwrap().unwrap();
        let server_result = server.wait_shutdown().await;

        // ASSERT
        assert_eq!(reply.message, "drained");
        server_result.unwrap();
    }

    #[tokio::test]
    async fn serve_unix_shutdown_closes_idle_connection() {
        // ARRANGE
        let mut server = TestServer::start(json_ok_handler).await;
        let mut client = common::connect(server.path()).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/ok").unwrap();
        let reply: Reply = client.call(request, Duration::from_secs(2)).await.unwrap();

        // ACT
        server.trigger_shutdown();
        let result = tokio::time::timeout(Duration::from_secs(2), server.wait_shutdown()).await;

        // ASSERT
        assert_eq!(reply.message, "ok");
        let server_result = result.expect("serve_unix should return after shutdown");
        server_result.unwrap();
        wait_closed(&client).await;
        drop(client);
    }

    #[tokio::test]
    async fn serve_connection_maps_handler_error_to_json_response() {
        // ARRANGE
        let (server_io, client_io) = UnixStream::pair().unwrap();
        let server = tokio::spawn(api_http::server::serve_connection(server_io, fail_internal));
        let mut client = api_http::client::handshake(client_io, Duration::from_secs(2))
            .await
            .unwrap();
        let request = api_http::client::empty_request(Method::Get, "/v1/fail").unwrap();

        // ACT
        let response = client.send(request).await.unwrap();
        let status = response.status();
        let bytes = api_http::upload::read_body(response.into_body(), 1024)
            .await
            .unwrap();
        let error: ApiError = serde_json::from_slice(&bytes).unwrap();
        drop(client);
        let result = server.await.unwrap();

        // ASSERT
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(error.code(), Code::Internal);
        assert_eq!(error.message(), "boom");
        result.unwrap();
    }

    #[tokio::test]
    async fn handshake_timeout_maps_stalled_io_to_timeout() {
        // ARRANGE
        let start = Instant::now();

        // ACT
        let error = api_http::client::handshake(StalledIo, Duration::from_millis(100))
            .await
            .err()
            .expect("stalled handshake should time out");

        // ASSERT
        assert_eq!(error.code(), Code::Timeout);
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn handshake_timeout_bounds_handshake_only() {
        // ARRANGE
        let server = TestServer::start(delayed_reply).await;
        let stream = UnixStream::connect(server.path()).await.unwrap();
        let mut client = api_http::client::handshake(stream, Duration::from_secs(1))
            .await
            .expect("handshake should complete within timeout");
        let request = api_http::client::empty_request(Method::Get, "/v1/delayed").unwrap();

        // ACT
        let reply: Reply = client.call(request, Duration::from_secs(5)).await.unwrap();

        // ASSERT
        assert_eq!(reply.message, "delayed");
        drop(client);
        server.abort().await;
    }

    #[tokio::test]
    async fn client_clone_serves_requests_on_live_connection() {
        // ARRANGE
        let server = TestServer::start(json_ok_handler).await;
        let mut client = common::connect(server.path()).await;
        let mut clone = client.clone();
        let first = api_http::client::empty_request(Method::Get, "/v1/first").unwrap();
        let second = api_http::client::empty_request(Method::Get, "/v1/second").unwrap();

        // ACT
        let first_reply: Reply = client.call(first, Duration::from_secs(2)).await.unwrap();
        let second_reply: Reply = clone.call(second, Duration::from_secs(2)).await.unwrap();

        // ASSERT
        assert!(clone.is_ready());
        assert_eq!(first_reply.message, "ok");
        assert_eq!(second_reply.message, "ok");
        drop(clone);
        drop(client);
        server.abort().await;
    }
}
