//! Integration tests for the HTTP/2 reverse proxy.

extern crate alloc;

mod fixtures;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::future::Ready;
    use core::time::Duration;

    use api::error::{ApiError, Code};
    use api::log::{Entries, Entry, Level, Stream};
    use api::route::Method;
    use api_http::body::Body;
    use apid::proxy::BackendPool;
    use http_body_util::BodyExt as _;
    use hyper::body::{Bytes, Incoming};
    use hyper::header::{CONTENT_TYPE, HeaderValue};
    use hyper::{Request, Response, StatusCode};
    use tempfile::TempDir;
    use tokio::sync::{Barrier, mpsc};

    use super::fixtures::mock_backend::MockBackend;

    const REQUEST_TIMEOUT: Duration = Duration::from_secs(1);

    fn json_ok(_request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Entries { entries: vec![] },
        ))
    }

    fn echo_log_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let entry = Entry {
            timestamp: 7,
            service: parts.uri.path().to_owned(),
            stream: Stream::Stdout,
            message: parts.uri.query().unwrap_or_default().to_owned(),
            level: Level::Info,
        };
        let mut response = api_http::json::response(
            StatusCode::OK,
            &Entries {
                entries: vec![entry],
            },
        )
        .expect("build JSON response");
        if let Some(value) = parts.headers.get("x-custom") {
            response.headers_mut().insert("x-echo", value.clone());
        }

        core::future::ready(Ok(response))
    }

    fn backend_error_handler(
        _request: Request<Incoming>,
    ) -> Ready<Result<Response<Body>, ApiError>> {
        core::future::ready(Err(ApiError::failed_precondition("disk blocked")))
    }

    fn header_names_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let mut names: Vec<&str> = parts
            .headers
            .iter()
            .map(|(name, _value)| name.as_str())
            .collect();
        names.sort_unstable();
        let body = names.join(",");

        core::future::ready(Ok(Response::new(Body::Full(Bytes::from(body)))))
    }

    fn proxy_inspection_handler(
        request: Request<Incoming>,
    ) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let authority = parts
            .uri
            .authority()
            .map_or("none", |authority| authority.as_str());
        let host = parts
            .headers
            .get("host")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("none");
        let fingerprint = parts
            .headers
            .get(api_http::header::CLIENT_FINGERPRINT)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("none");
        let fingerprint_count = parts
            .headers
            .get_all(api_http::header::CLIENT_FINGERPRINT)
            .iter()
            .count();
        let body = format!(
            "{}|{authority}|{host}|{fingerprint}|{fingerprint_count}",
            parts.uri
        );

        core::future::ready(Ok(Response::new(Body::Full(Bytes::from(body)))))
    }

    fn ndjson_handler(_request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (tx, rx) = mpsc::channel(4);
        tokio::spawn(async move {
            let _first = tx
                .send(Bytes::from_static(b"{\"message\":\"one\"}\n"))
                .await;
            tokio::time::sleep(Duration::from_millis(40)).await;
            let _second = tx
                .send(Bytes::from_static(b"{\"message\":\"two\"}\n"))
                .await;
        });

        core::future::ready(Ok(api_http::ndjson::response(rx)))
    }

    async fn upload_echo_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let content_type = request
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let path = request.uri().path().to_owned();
        let query = request.uri().query().unwrap_or_default().to_owned();
        let bytes = api_http::upload::read_body(request.into_body(), 1024).await?;
        let echoed = format!(
            "{path}?{query}|{content_type}|{}",
            String::from_utf8_lossy(&bytes)
        );

        Ok(Response::new(Body::Full(Bytes::from(echoed))))
    }

    async fn barrier_handler(
        barrier: Arc<Barrier>,
        _request: Request<Incoming>,
    ) -> Result<Response<Body>, ApiError> {
        let _wait = barrier.wait().await;

        api_http::json::response(StatusCode::OK, &Entries { entries: vec![] })
    }

    async fn body_bytes(response: Response<Body>) -> Bytes {
        response
            .into_body()
            .collect()
            .await
            .expect("collect response body")
            .to_bytes()
    }

    async fn join_requests(
        pool: &BackendPool,
        socket_path: &str,
    ) -> (
        Result<Response<Body>, ApiError>,
        Result<Response<Body>, ApiError>,
    ) {
        let first = apid::proxy::forward(
            pool,
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("request"),
            socket_path,
        );
        let second = apid::proxy::forward(
            pool,
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("request"),
            socket_path,
        );

        tokio::join!(first, second)
    }

    #[tokio::test]
    async fn proxy_preserves_json_path_query_headers_and_status() {
        // ARRANGE
        let backend = MockBackend::start(echo_log_handler).expect("mock backend");
        let socket_path = backend.socket_path().to_str().unwrap().to_owned();
        let pool = BackendPool::from_socket(&socket_path);
        let mut request =
            api_http::client::empty_request(Method::Get, "/v1/logs?service=kernel&tail=5")
                .expect("request");
        request
            .headers_mut()
            .insert("x-custom", HeaderValue::from_static("echo-me"));

        // ACT
        let response = apid::proxy::forward(&pool, request, &socket_path)
            .await
            .expect("proxy success");

        // ASSERT
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("application/json")
        );
        assert_eq!(
            response
                .headers()
                .get("x-echo")
                .and_then(|value| value.to_str().ok()),
            Some("echo-me")
        );
        let body = body_bytes(response).await;
        assert_eq!(
            body.as_ref(),
            br#"{"entries":[{"timestamp":7,"service":"/v1/logs","stream":"stdout","message":"service=kernel&tail=5","level":"info"}]}"#
        );
        assert_eq!(backend.connections(), 1);
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_strips_hop_by_hop_and_connection_nominated_headers() {
        // ARRANGE
        let backend = MockBackend::start(header_names_handler).expect("mock backend");
        let socket_path = backend.socket_path().to_str().unwrap().to_owned();
        let pool = BackendPool::from_socket(&socket_path);
        let mut request =
            api_http::client::empty_request(Method::Post, "/v1/install/plan").expect("request");
        let headers = request.headers_mut();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert("x-custom", HeaderValue::from_static("keep-me"));
        headers.insert(
            "connection",
            HeaderValue::from_static("keep-alive, x-nominated"),
        );
        headers.insert("keep-alive", HeaderValue::from_static("timeout=5"));
        headers.insert("proxy-authenticate", HeaderValue::from_static("Basic"));
        headers.insert("proxy-authorization", HeaderValue::from_static("Basic abc"));
        headers.insert("proxy-connection", HeaderValue::from_static("keep-alive"));
        headers.insert("te", HeaderValue::from_static("trailers"));
        headers.insert("trailer", HeaderValue::from_static("x-trailer"));
        headers.insert("transfer-encoding", HeaderValue::from_static("chunked"));
        headers.insert("upgrade", HeaderValue::from_static("h2c"));
        headers.insert("x-nominated", HeaderValue::from_static("drop-me"));
        headers.insert("host", HeaderValue::from_static("spoofed.example"));

        // ACT
        let response = apid::proxy::forward(&pool, request, &socket_path)
            .await
            .expect("proxy success");
        let body = body_bytes(response).await;
        let names = core::str::from_utf8(&body).expect("UTF-8 header names");
        let names: Vec<&str> = names.split(',').collect();

        // ASSERT
        assert!(names.contains(&"content-type"));
        assert!(names.contains(&"x-custom"));
        let stripped = [
            "connection",
            "keep-alive",
            "proxy-authenticate",
            "proxy-authorization",
            "proxy-connection",
            "te",
            "trailer",
            "transfer-encoding",
            "upgrade",
            "x-nominated",
            "host",
        ];
        let forwarded: Vec<&str> = names
            .iter()
            .copied()
            .filter(|name| stripped.contains(name))
            .collect();
        assert!(
            forwarded.is_empty(),
            "hop-by-hop headers forwarded: {forwarded:?}"
        );
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_keeps_identity_header_when_connection_nominates_it() {
        // ARRANGE
        let backend = MockBackend::start(proxy_inspection_handler).expect("mock backend");
        let socket_path = backend.socket_path().to_str().unwrap().to_owned();
        let pool = BackendPool::from_socket(&socket_path);
        let mut request =
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("request");
        let headers = request.headers_mut();
        headers.insert(
            api_http::header::CLIENT_FINGERPRINT,
            HeaderValue::from_static("authenticated"),
        );
        headers.insert(
            "connection",
            HeaderValue::from_static("x-muak-client-fingerprint, keep-alive"),
        );

        // ACT
        let response = apid::proxy::forward(&pool, request, &socket_path)
            .await
            .expect("proxy success");
        let body = body_bytes(response).await;

        // ASSERT
        assert_eq!(
            core::str::from_utf8(&body).expect("UTF-8 inspection body"),
            "/v1/logs|none|none|authenticated|1"
        );
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_clears_forwarded_uri_authority_and_host() {
        // ARRANGE
        let backend = MockBackend::start(proxy_inspection_handler).expect("mock backend");
        let socket_path = backend.socket_path().to_str().unwrap().to_owned();
        let pool = BackendPool::from_socket(&socket_path);
        let mut request =
            api_http::client::empty_request(Method::Get, "/v1/logs?tail=5").expect("request");
        request
            .headers_mut()
            .insert("host", HeaderValue::from_static("spoofed-host.example"));
        *request.uri_mut() = "http://spoofed-authority.example:8080/v1/logs?tail=5"
            .parse()
            .expect("absolute URI");

        // ACT
        let response = apid::proxy::forward(&pool, request, &socket_path)
            .await
            .expect("proxy success");
        let body = body_bytes(response).await;

        // ASSERT
        assert_eq!(
            core::str::from_utf8(&body).expect("UTF-8 inspection body"),
            "/v1/logs?tail=5|none|none|none|0"
        );
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_parses_only_valid_tokens_from_non_utf8_connection_header() {
        // ARRANGE
        let backend = MockBackend::start(header_names_handler).expect("mock backend");
        let socket_path = backend.socket_path().to_str().unwrap().to_owned();
        let pool = BackendPool::from_socket(&socket_path);
        let mut request =
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("request");
        let headers = request.headers_mut();
        headers.insert(
            "connection",
            HeaderValue::from_bytes(b"\xff, x-nominated").expect("non-UTF8 header value"),
        );
        headers.insert("keep-alive", HeaderValue::from_static("timeout=5"));
        headers.insert("x-nominated", HeaderValue::from_static("drop-me"));
        headers.insert("x-custom", HeaderValue::from_static("keep-me"));

        // ACT
        let response = apid::proxy::forward(&pool, request, &socket_path)
            .await
            .expect("proxy success");
        let body = body_bytes(response).await;
        let names = core::str::from_utf8(&body).expect("UTF-8 header names");
        let names: Vec<&str> = names.split(',').collect();

        // ASSERT
        assert!(names.contains(&"x-custom"));
        assert!(!names.contains(&"connection"));
        assert!(!names.contains(&"keep-alive"));
        assert!(!names.contains(&"x-nominated"));
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_streams_ndjson_frames_without_waiting_for_completion() {
        // ARRANGE
        let backend = MockBackend::start(ndjson_handler).expect("mock backend");
        let socket_path = backend.socket_path().to_str().unwrap().to_owned();
        let pool = BackendPool::from_socket(&socket_path);

        // ACT
        let response = tokio::time::timeout(
            REQUEST_TIMEOUT,
            apid::proxy::forward(
                &pool,
                api_http::client::empty_request(Method::Get, "/v1/logs/follow").expect("request"),
                &socket_path,
            ),
        )
        .await
        .expect("headers must not wait for stream completion")
        .expect("proxy success");
        let mut body = response.into_body();
        let first = tokio::time::timeout(REQUEST_TIMEOUT, body.frame())
            .await
            .expect("first frame timed out")
            .expect("missing first frame")
            .expect("first frame error");
        let second = tokio::time::timeout(REQUEST_TIMEOUT, body.frame())
            .await
            .expect("second frame timed out")
            .expect("missing second frame")
            .expect("second frame error");
        let trailing = tokio::time::timeout(REQUEST_TIMEOUT, body.collect())
            .await
            .expect("end timed out")
            .expect("body error")
            .to_bytes();

        // ASSERT
        assert_eq!(
            first.into_data().expect("first data").as_ref(),
            b"{\"message\":\"one\"}\n"
        );
        assert_eq!(
            second.into_data().expect("second data").as_ref(),
            b"{\"message\":\"two\"}\n"
        );
        assert_eq!(trailing.as_ref(), b"");
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_preserves_raw_upload_body_path_query_and_content_type() {
        // ARRANGE
        let backend = MockBackend::start(upload_echo_handler).expect("mock backend");
        let socket_path = backend.socket_path().to_str().unwrap().to_owned();
        let pool = BackendPool::from_socket(&socket_path);
        let request = api_http::client::raw_request(
            Method::Put,
            "/v1/vms/vm-1/files?filename=foo%20bar",
            "application/octet-stream",
            Body::Full(Bytes::from_static(b"upload-bytes")),
        )
        .expect("request");

        // ACT
        let response = apid::proxy::forward(&pool, request, &socket_path)
            .await
            .expect("proxy success");
        let body = body_bytes(response).await;

        // ASSERT
        assert_eq!(
            body.as_ref(),
            b"/v1/vms/vm-1/files?filename=foo%20bar|application/octet-stream|upload-bytes"
        );
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_pool_reuses_connection_and_reconnects_after_shutdown() {
        // ARRANGE
        let dir = TempDir::new().expect("temp dir");
        let path = dir.path().join("backend.sock");
        let first_backend = MockBackend::start_at(path.clone(), json_ok).expect("first backend");
        let socket_path = path.to_str().unwrap().to_owned();
        let pool = BackendPool::from_socket(&socket_path);

        // ACT
        let first = apid::proxy::forward(
            &pool,
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("request"),
            &socket_path,
        )
        .await
        .expect("first request");
        let second = apid::proxy::forward(
            &pool,
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("request"),
            &socket_path,
        )
        .await
        .expect("pooled request");
        let reused_connections = first_backend.connections();
        first_backend.shutdown().await;
        let failed = apid::proxy::forward(
            &pool,
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("request"),
            &socket_path,
        )
        .await
        .err()
        .expect("shutdown must invalidate pooled connection");
        let second_backend = MockBackend::start_at(path.clone(), json_ok).expect("second backend");
        let reconnected = apid::proxy::forward(
            &pool,
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("request"),
            &socket_path,
        )
        .await
        .expect("reconnect after failure");

        // ASSERT
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(second.status(), StatusCode::OK);
        assert_eq!(reused_connections, 1);
        assert_eq!(failed.code(), Code::Unavailable);
        assert_eq!(reconnected.status(), StatusCode::OK);
        assert_eq!(second_backend.connections(), 1);
        second_backend.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_releases_pool_lock_before_send_for_concurrent_requests() {
        // ARRANGE
        let barrier = Arc::new(Barrier::new(2));
        let handler = Arc::clone(&barrier);
        let backend =
            MockBackend::start(move |request| barrier_handler(Arc::clone(&handler), request))
                .expect("mock backend");
        let socket_path = backend.socket_path().to_str().unwrap().to_owned();
        let pool = BackendPool::from_socket(&socket_path);

        // ACT
        let outcome =
            tokio::time::timeout(REQUEST_TIMEOUT, join_requests(&pool, &socket_path)).await;

        // ASSERT
        let (first_result, second_result) =
            outcome.expect("pool lock must not be held across send");
        assert_eq!(
            first_result.expect("first request").status(),
            StatusCode::OK
        );
        assert_eq!(
            second_result.expect("second request").status(),
            StatusCode::OK
        );
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_passes_backend_errors_through_unchanged() {
        // ARRANGE
        let backend = MockBackend::start(backend_error_handler).expect("mock backend");
        let socket_path = backend.socket_path().to_str().unwrap().to_owned();
        let pool = BackendPool::from_socket(&socket_path);

        // ACT
        let response = apid::proxy::forward(
            &pool,
            api_http::client::empty_request(Method::Post, "/v1/install/plan").expect("request"),
            &socket_path,
        )
        .await
        .expect("backend error response must be forwarded");

        // ASSERT
        assert_eq!(response.status(), StatusCode::PRECONDITION_FAILED);
        assert_eq!(
            response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("application/json")
        );
        let body = body_bytes(response).await;
        assert_eq!(
            body.as_ref(),
            br#"{"code":"failed_precondition","message":"disk blocked"}"#
        );
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_unavailable_backend_returns_unavailable_error() {
        // ARRANGE
        let socket_path = "/tmp/apid-missing-backend-12345.sock";
        let pool = BackendPool::from_socket(socket_path);

        // ACT
        let result = apid::proxy::forward(
            &pool,
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("request"),
            socket_path,
        )
        .await;

        // ASSERT
        let error = result.err().expect("missing backend must fail");
        assert_eq!(error.code(), Code::Unavailable);
        assert!(error.message().contains("Failed to connect"));
        assert!(error.message().contains(socket_path));
    }
}
