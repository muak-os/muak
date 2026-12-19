#[cfg(test)]
mod tests {
    use core::convert::Infallible;
    use core::time::Duration;
    use std::path::{Path, PathBuf};

    use http_body_util::{BodyExt as _, StreamBody};
    use hyper::body::{Bytes, Frame, Incoming};
    use hyper::header::{CONTENT_TYPE, HeaderMap, HeaderValue};
    use hyper::server::conn::http2;
    use hyper::service::service_fn;
    use hyper::{Method, Request, Response, StatusCode};
    use hyper_util::rt::{TokioExecutor, TokioIo};
    use reconcile_api_unix::client::Client;
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use tokio::net::{UnixListener, UnixStream};
    use tokio::sync::mpsc;
    use tokio::task::JoinHandle;
    use tokio_stream::wrappers::ReceiverStream;

    const TEST_TIMEOUT: Duration = Duration::from_secs(5);

    type TestBody = StreamBody<ReceiverStream<Result<Frame<Bytes>, std::io::Error>>>;
    type Item = Result<Frame<Bytes>, std::io::Error>;

    struct TestServer {
        path: PathBuf,
        _dir: TempDir,
        task: JoinHandle<()>,
    }

    impl TestServer {
        fn start<F, Fut>(handler: F) -> Self
        where
            F: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output = Response<TestBody>> + Send + 'static,
        {
            let dir = TempDir::new().unwrap();
            let path = dir.path().join("reconcile.sock");
            let listener = UnixListener::bind(&path).unwrap();
            let task = tokio::spawn(accept_loop(listener, handler));

            Self {
                path,
                _dir: dir,
                task,
            }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    async fn accept_loop<F, Fut>(listener: UnixListener, handler: F)
    where
        F: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Response<TestBody>> + Send + 'static,
    {
        while let Ok((stream, _addr)) = listener.accept().await {
            let handler = handler.clone();
            tokio::spawn(serve_connection(stream, handler));
        }
    }

    async fn serve_connection<F, Fut>(stream: UnixStream, handler: F)
    where
        F: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Response<TestBody>> + Send + 'static,
    {
        let io = TokioIo::new(stream);
        let service = service_fn(move |request| service_call(handler.clone(), request));
        let _result = http2::Builder::new(TokioExecutor::new())
            .serve_connection(io, service)
            .await;
    }

    async fn service_call<F, Fut>(
        handler: F,
        request: Request<Incoming>,
    ) -> Result<Response<TestBody>, Infallible>
    where
        F: Fn(Request<Incoming>) -> Fut,
        Fut: Future<Output = Response<TestBody>>,
    {
        Ok(handler(request).await)
    }

    fn build_response(
        status: StatusCode,
        content_type: &'static str,
        items: Vec<Item>,
        delay: Duration,
    ) -> Response<TestBody> {
        let (sender, receiver) = mpsc::channel(items.len().max(1));
        tokio::spawn(send_items(sender, items, delay));
        let mut response = Response::new(StreamBody::new(ReceiverStream::new(receiver)));
        *response.status_mut() = status;
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static(content_type));

        response
    }

    async fn send_items(sender: mpsc::Sender<Item>, items: Vec<Item>, delay: Duration) {
        for item in items {
            let _result = sender.send(item).await;
            tokio::time::sleep(delay).await;
        }
    }

    fn json_response(status: StatusCode, value: &Value) -> Response<TestBody> {
        let items = vec![Ok(Frame::data(Bytes::from(value.to_string())))];

        build_response(status, "application/json", items, Duration::ZERO)
    }

    fn chunked_response(
        status: StatusCode,
        content_type: &'static str,
        chunks: Vec<Vec<u8>>,
        delay: Duration,
    ) -> Response<TestBody> {
        let items = chunks
            .into_iter()
            .map(|chunk| Ok(Frame::data(Bytes::from(chunk))))
            .collect();

        build_response(status, content_type, items, delay)
    }

    fn failing_response(
        status: StatusCode,
        content_type: &'static str,
        prefix: Vec<u8>,
        message: &str,
    ) -> Response<TestBody> {
        let items = vec![
            Ok(Frame::data(Bytes::from(prefix))),
            Err(std::io::Error::other(message.to_owned())),
        ];

        build_response(status, content_type, items, Duration::from_millis(5))
    }

    fn header_string(headers: &HeaderMap, name: &str) -> Option<String> {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    }

    async fn unexpected_handler(_request: Request<Incoming>) -> Response<TestBody> {
        json_response(StatusCode::OK, &json!({ "unexpected": true }))
    }

    async fn catalog_handler(request: Request<Incoming>) -> Response<TestBody> {
        let valid = request.method() == Method::GET
            && request.uri().path() == "/apis"
            && !request.headers().contains_key(CONTENT_TYPE);

        if valid {
            json_response(
                StatusCode::OK,
                &json!({ "api_version": "v1", "resources": [] }),
            )
        } else {
            json_response(StatusCode::BAD_REQUEST, &json!({ "reason": "Invalid" }))
        }
    }

    async fn post_handler(request: Request<Incoming>) -> Response<TestBody> {
        let method = request.method().as_str().to_owned();
        let path = request.uri().path().to_owned();
        let content_type = header_string(request.headers(), "content-type");
        let body = match request.into_body().collect().await {
            Ok(collected) => collected.to_bytes(),
            Err(_) => {
                return json_response(StatusCode::BAD_REQUEST, &json!({ "reason": "BadBody" }));
            }
        };

        post_response(&path, &method, content_type.as_deref(), &body)
    }

    fn post_response(
        path: &str,
        method: &str,
        content_type: Option<&str>,
        body: &[u8],
    ) -> Response<TestBody> {
        match path {
            "/empty" => empty_post_response(method, content_type, body),
            "/apply" => apply_post_response(method, content_type, body),
            "/apply-toml" => apply_toml_response(method, content_type, body),
            "/headerless" => headerless_post_response(method, content_type, body),
            "/missing" => json_response(
                StatusCode::NOT_FOUND,
                &json!({ "reason": "NotFound", "message": "missing" }),
            ),
            "/unprocessable" => json_response(
                StatusCode::UNPROCESSABLE_ENTITY,
                &json!({ "reason": "Invalid", "message": "bad spec" }),
            ),
            _ => json_response(StatusCode::NOT_FOUND, &json!({ "reason": "NotFound" })),
        }
    }

    fn empty_post_response(
        method: &str,
        content_type: Option<&str>,
        body: &[u8],
    ) -> Response<TestBody> {
        let valid = method == "POST" && content_type == Some("application/json") && body.is_empty();

        if valid {
            json_response(StatusCode::CREATED, &json!({ "created": true }))
        } else {
            json_response(
                StatusCode::BAD_REQUEST,
                &json!({
                    "content_type": content_type,
                    "body": String::from_utf8_lossy(body).into_owned(),
                }),
            )
        }
    }

    fn apply_post_response(
        method: &str,
        content_type: Option<&str>,
        body: &[u8],
    ) -> Response<TestBody> {
        let parsed: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let valid = method == "POST"
            && content_type == Some("application/json")
            && parsed == json!([{ "name": "link-a" }]);

        if valid {
            json_response(
                StatusCode::CREATED,
                &json!({ "resource_version": 1_u64, "status": "created" }),
            )
        } else {
            json_response(StatusCode::BAD_REQUEST, &json!({ "reason": "Invalid" }))
        }
    }

    fn apply_toml_response(
        method: &str,
        content_type: Option<&str>,
        body: &[u8],
    ) -> Response<TestBody> {
        let valid = method == "POST"
            && content_type == Some("application/toml")
            && body == b"api_version = \"reconcile.dev/v1\"\n";

        if valid {
            json_response(
                StatusCode::OK,
                &json!({ "created": [], "updated": [], "deleted": [] }),
            )
        } else {
            json_response(StatusCode::BAD_REQUEST, &json!({ "reason": "Invalid" }))
        }
    }

    fn headerless_post_response(
        method: &str,
        content_type: Option<&str>,
        body: &[u8],
    ) -> Response<TestBody> {
        let valid = method == "POST" && content_type.is_none() && body.is_empty();

        if valid {
            json_response(StatusCode::OK, &json!({ "accepted": true }))
        } else {
            json_response(StatusCode::BAD_REQUEST, &json!({ "reason": "Invalid" }))
        }
    }

    fn watch_chunks() -> Vec<Vec<u8>> {
        vec![
            b"{\"name\":\"a\"}\n".to_vec(),
            b"{\"name\":\"b\"}\r\n".to_vec(),
            b"{\"name\":\"text".to_vec(),
            vec![0xC3],
            vec![0xA9, b'"', b'}', b'\n'],
            b"{\"name\":\"tail\"}".to_vec(),
        ]
    }

    async fn watch_handler(request: Request<Incoming>) -> Response<TestBody> {
        if request.method() == Method::GET && request.uri().path() == "/watch" {
            chunked_response(
                StatusCode::OK,
                "application/x-ndjson",
                watch_chunks(),
                Duration::from_millis(10),
            )
        } else {
            json_response(StatusCode::NOT_FOUND, &json!({ "reason": "NotFound" }))
        }
    }

    async fn invalid_json_handler(_request: Request<Incoming>) -> Response<TestBody> {
        chunked_response(
            StatusCode::OK,
            "application/json",
            vec![b"not-json".to_vec()],
            Duration::ZERO,
        )
    }

    async fn plain_handler(request: Request<Incoming>) -> Response<TestBody> {
        if request.method() == Method::GET && request.uri().path() == "/plain" {
            chunked_response(
                StatusCode::OK,
                "application/json",
                vec![b"{\"api_version\":\"v1\"}".to_vec()],
                Duration::ZERO,
            )
        } else {
            json_response(StatusCode::NOT_FOUND, &json!({ "reason": "NotFound" }))
        }
    }

    async fn gone_handler(request: Request<Incoming>) -> Response<TestBody> {
        if request.method() == Method::GET && request.uri().path() == "/gone" {
            chunked_response(
                StatusCode::GONE,
                "application/json",
                vec![b"{\"reason\":\"Gone\",\"message\":\"too old\"}\n".to_vec()],
                Duration::ZERO,
            )
        } else {
            json_response(StatusCode::NOT_FOUND, &json!({ "reason": "NotFound" }))
        }
    }

    async fn broken_handler(request: Request<Incoming>) -> Response<TestBody> {
        match request.uri().path() {
            "/broken-stream" => failing_response(
                StatusCode::OK,
                "application/x-ndjson",
                b"partial\n".to_vec(),
                "server body failure",
            ),
            _ => failing_response(
                StatusCode::OK,
                "application/json",
                b"{\"partial\":".to_vec(),
                "server body failure",
            ),
        }
    }

    async fn read_watch(client: &mut Client) -> (u16, Option<String>, Vec<String>, Option<String>) {
        let response = client.stream("/watch").await.unwrap();
        let status = response.status;
        let content_type = response.content_type;
        let mut stream = response.lines;
        let mut lines = Vec::new();
        while let Some(line) = stream.next_line().await.unwrap() {
            lines.push(line);
        }
        let eof = stream.next_line().await.unwrap();

        (status, content_type, lines, eof)
    }

    async fn read_single(
        client: &mut Client,
        path: &str,
    ) -> (u16, Option<String>, Option<String>, Option<String>) {
        let response = client.stream(path).await.unwrap();
        let status = response.status;
        let content_type = response.content_type;
        let mut stream = response.lines;
        let line = stream.next_line().await.unwrap();
        let eof = stream.next_line().await.unwrap();

        (status, content_type, line, eof)
    }

    #[tokio::test]
    async fn connect_missing_socket_returns_not_found() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            connect_missing_socket_returns_not_found_body(),
        )
        .await
        .unwrap();
    }

    async fn connect_missing_socket_returns_not_found_body() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("missing.sock");
        let path_text = path.display().to_string();

        // ACT
        let result = Client::connect(&path).await;

        // ASSERT
        let error = result.err().unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        assert!(error.to_string().contains(&path_text));
    }

    #[tokio::test]
    async fn connect_stale_socket_returns_connection_refused_with_path() {
        tokio::time::timeout(TEST_TIMEOUT, connect_stale_socket_body())
            .await
            .unwrap();
    }

    async fn connect_stale_socket_body() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("stale.sock");
        let listener = UnixListener::bind(&path).unwrap();
        drop(listener);
        let path_text = path.display().to_string();

        // ACT
        let result = Client::connect(&path).await;

        // ASSERT
        let error = result.err().unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::ConnectionRefused);
        assert!(error.to_string().contains(&path_text));
    }

    #[tokio::test]
    async fn request_rejects_invalid_method_and_relative_path() {
        tokio::time::timeout(TEST_TIMEOUT, request_rejects_invalid_path_body())
            .await
            .unwrap();
    }

    async fn request_rejects_invalid_path_body() {
        // ARRANGE
        let server = TestServer::start(unexpected_handler);
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let bad_method = client
            .request("BAD METHOD", "/apis", None)
            .await
            .err()
            .unwrap();
        let empty_method = client.request("", "/apis", None).await.err().unwrap();
        let relative = client.request("GET", "apis", None).await.err().unwrap();
        let empty = client.request("GET", "", None).await.err().unwrap();
        let typed_relative = client
            .request_with_content_type("POST", "apply", Some("application/toml"), Some(b"x"))
            .await
            .err()
            .unwrap();
        let typed_empty = client
            .request_with_content_type("POST", "", Some("application/toml"), Some(b"x"))
            .await
            .err()
            .unwrap();
        let stream_relative = client.stream("apis").await.err().unwrap();
        let stream_empty = client.stream("").await.err().unwrap();

        // ASSERT
        assert_eq!(bad_method.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(empty_method.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(relative.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(empty.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(typed_relative.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(typed_empty.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(stream_relative.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(stream_empty.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[tokio::test]
    async fn request_gets_json_catalog() {
        tokio::time::timeout(TEST_TIMEOUT, catalog_case())
            .await
            .unwrap();
    }

    async fn catalog_case() {
        // ARRANGE
        let server = TestServer::start(catalog_handler);
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let response = client.request("GET", "/apis", None).await.unwrap();

        // ASSERT
        assert_eq!(response.status, 200);
        assert!(response.is_success());
        assert_eq!(response.content_type.as_deref(), Some("application/json"));
        assert_eq!(
            response.json().unwrap(),
            json!({ "api_version": "v1", "resources": [] })
        );
    }

    #[tokio::test]
    async fn request_posts_body_with_content_type_and_preserves_error_status() {
        tokio::time::timeout(TEST_TIMEOUT, post_case())
            .await
            .unwrap();
    }

    async fn post_case() {
        // ARRANGE
        let server = TestServer::start(post_handler);
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let empty = client.request("POST", "/empty", Some(b"")).await.unwrap();
        let apply = client
            .request("POST", "/apply", Some(br#"[{"name":"link-a"}]"#))
            .await
            .unwrap();
        let missing = client
            .request("POST", "/missing", Some(b"{}"))
            .await
            .unwrap();
        let unprocessable = client
            .request("POST", "/unprocessable", Some(b"{}"))
            .await
            .unwrap();

        // ASSERT
        assert_eq!(empty.status, 201);
        assert!(empty.is_success());
        assert_eq!(empty.content_type.as_deref(), Some("application/json"));
        assert_eq!(empty.json().unwrap(), json!({ "created": true }));
        assert_eq!(apply.status, 201);
        assert!(apply.is_success());
        assert_eq!(
            apply.json().unwrap(),
            json!({ "resource_version": 1_u64, "status": "created" })
        );
        assert_eq!(missing.status, 404);
        assert!(!missing.is_success());
        assert_eq!(
            missing.json().unwrap(),
            json!({ "reason": "NotFound", "message": "missing" })
        );
        assert_eq!(unprocessable.status, 422);
        assert!(!unprocessable.is_success());
        assert_eq!(
            unprocessable.json().unwrap(),
            json!({ "reason": "Invalid", "message": "bad spec" })
        );
    }

    #[tokio::test]
    async fn request_with_content_type_sends_custom_header_and_bytes() {
        tokio::time::timeout(TEST_TIMEOUT, custom_content_type_case())
            .await
            .unwrap();
    }

    async fn custom_content_type_case() {
        // ARRANGE
        let server = TestServer::start(post_handler);
        let mut client = Client::connect(server.path()).await.unwrap();
        let body = b"api_version = \"reconcile.dev/v1\"\n";

        // ACT
        let response = client
            .request_with_content_type("POST", "/apply-toml", Some("application/toml"), Some(body))
            .await
            .unwrap();

        // ASSERT
        assert_eq!(response.status, 200);
        assert!(response.is_success());
        assert_eq!(
            response.json().unwrap(),
            json!({ "created": [], "updated": [], "deleted": [] })
        );
    }

    #[tokio::test]
    async fn request_with_content_type_omits_header_without_body() {
        tokio::time::timeout(TEST_TIMEOUT, headerless_case())
            .await
            .unwrap();
    }

    async fn headerless_case() {
        // ARRANGE
        let server = TestServer::start(post_handler);
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let response = client
            .request_with_content_type("POST", "/headerless", Some("application/toml"), None)
            .await
            .unwrap();
        let invalid = client
            .request_with_content_type("POST", "/headerless", Some("application/toml\n"), None)
            .await
            .unwrap();

        // ASSERT
        assert_eq!(response.status, 200);
        assert_eq!(response.json().unwrap(), json!({ "accepted": true }));
        assert_eq!(invalid.status, 200);
        assert_eq!(invalid.json().unwrap(), json!({ "accepted": true }));
    }

    #[tokio::test]
    async fn request_with_content_type_rejects_invalid_header_value() {
        tokio::time::timeout(TEST_TIMEOUT, invalid_header_case())
            .await
            .unwrap();
    }

    async fn invalid_header_case() {
        // ARRANGE
        let server = TestServer::start(unexpected_handler);
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let error = client
            .request_with_content_type("POST", "/apply", Some("application/toml\n"), Some(b"x"))
            .await
            .err()
            .unwrap();

        // ASSERT
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[tokio::test]
    async fn stream_reads_ndjson_lines_across_chunks_and_crlf() {
        tokio::time::timeout(TEST_TIMEOUT, ndjson_stream_case())
            .await
            .unwrap();
    }

    async fn ndjson_stream_case() {
        // ARRANGE
        let server = TestServer::start(watch_handler);
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let (status, content_type, lines, eof) = read_watch(&mut client).await;

        // ASSERT
        assert_eq!(status, 200);
        assert_eq!(content_type.as_deref(), Some("application/x-ndjson"));
        assert_eq!(
            lines,
            vec![
                "{\"name\":\"a\"}",
                "{\"name\":\"b\"}",
                "{\"name\":\"texté\"}",
                "{\"name\":\"tail\"}",
            ]
        );
        assert_eq!(eof, None);
    }

    #[tokio::test]
    async fn response_json_rejects_invalid_body() {
        tokio::time::timeout(TEST_TIMEOUT, invalid_json_case())
            .await
            .unwrap();
    }

    async fn invalid_json_case() {
        // ARRANGE
        let server = TestServer::start(invalid_json_handler);
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let response = client.request("GET", "/invalid", None).await.unwrap();
        let error = response.json().unwrap_err();

        // ASSERT
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn stream_reads_plain_json_body_to_eof() {
        tokio::time::timeout(TEST_TIMEOUT, plain_stream_case())
            .await
            .unwrap();
    }

    async fn plain_stream_case() {
        // ARRANGE
        let server = TestServer::start(plain_handler);
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let (status, content_type, line, eof) = read_single(&mut client, "/plain").await;

        // ASSERT
        assert_eq!(status, 200);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(line.as_deref(), Some("{\"api_version\":\"v1\"}"));
        assert_eq!(eof, None);
    }

    #[tokio::test]
    async fn stream_error_status_keeps_envelope() {
        tokio::time::timeout(TEST_TIMEOUT, gone_stream_case())
            .await
            .unwrap();
    }

    async fn gone_stream_case() {
        // ARRANGE
        let server = TestServer::start(gone_handler);
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let (status, content_type, line, eof) = read_single(&mut client, "/gone").await;

        // ASSERT
        assert_eq!(status, 410);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(
            serde_json::from_str::<Value>(&line.unwrap()).unwrap(),
            json!({ "reason": "Gone", "message": "too old" })
        );
        assert_eq!(eof, None);
    }

    #[tokio::test]
    async fn stream_body_error_includes_socket_path() {
        tokio::time::timeout(TEST_TIMEOUT, stream_body_error_case())
            .await
            .unwrap();
    }

    async fn stream_body_error_case() {
        // ARRANGE
        let server = TestServer::start(broken_handler);
        let mut client = Client::connect(server.path()).await.unwrap();
        let path = server.path().display().to_string();

        // ACT
        let response = client.stream("/broken-stream").await.unwrap();
        let mut stream = response.lines;
        let first = stream.next_line().await.unwrap();
        let error = stream.next_line().await.unwrap_err();

        // ASSERT
        assert_eq!(first.as_deref(), Some("partial"));
        assert_eq!(error.kind(), std::io::ErrorKind::Other);
        assert!(error.to_string().contains(&path));
    }

    #[tokio::test]
    async fn request_body_error_includes_socket_path() {
        tokio::time::timeout(TEST_TIMEOUT, request_body_error_case())
            .await
            .unwrap();
    }

    async fn request_body_error_case() {
        // ARRANGE
        let server = TestServer::start(broken_handler);
        let mut client = Client::connect(server.path()).await.unwrap();
        let path = server.path().display().to_string();

        // ACT
        let error = client
            .request("GET", "/broken-request", None)
            .await
            .err()
            .unwrap();

        // ASSERT
        assert_eq!(error.kind(), std::io::ErrorKind::Other);
        assert!(error.to_string().contains(&path));
    }

    #[tokio::test]
    async fn request_transport_error_includes_socket_path() {
        tokio::time::timeout(TEST_TIMEOUT, transport_error_case())
            .await
            .unwrap();
    }

    async fn transport_error_case() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("closing.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let _result = listener.accept().await;
        });
        let mut client = Client::connect(&path).await.unwrap();
        let path_text = path.display().to_string();

        // ACT
        let error = client.request("GET", "/apis", None).await.err().unwrap();

        // ASSERT
        assert!(error.to_string().contains(&path_text));
        server.await.unwrap();
    }
}
