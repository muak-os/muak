//! Integration tests for the reconcile HTTP adapter and shared operations.

extern crate alloc;

mod common;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::future::Ready;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use core::time::Duration;
    use std::path::Path;
    use std::sync::Mutex;

    use api::error::{ApiError, Code};
    use api_http::body::{Body, Lines};
    use api_http::client::reconcile::{self, Adapter};
    use api_http::{json, ndjson, upload};
    use hyper::body::{Bytes, Incoming};
    use hyper::header::{CONTENT_TYPE, HeaderValue};
    use hyper::{Request, Response, StatusCode};
    use reconcile_client::path::Target;
    use reconcile_client::wire::identity::{Precondition, ResourceKey};
    use reconcile_client::wire::response::{ApplyResult, ListPage};
    use reconcile_client::{WatchLines as _, ops};
    use serde_json::{Value, json};
    use tokio::sync::mpsc;

    use crate::common::{self, TestServer};

    const API_VERSION: &str = "network.muak.dev/v1alpha1";
    const COLLECTION: &str = "links";
    const TIMEOUT: Duration = Duration::from_secs(2);

    #[derive(Clone, Copy)]
    enum ExpectedMessage {
        Exact(&'static str),
        Contains(&'static [&'static str]),
    }

    fn resource_value(name: &str) -> Value {
        json!({
            "api_version": API_VERSION,
            "kind": "Link",
            "name": name,
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 2_u64,
            "observed_generation": 0_u64,
            "finalizers": [],
            "spec": {},
        })
    }

    fn precondition() -> Precondition {
        Precondition {
            uid: 3,
            resource_version: 7,
        }
    }

    async fn metadata_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let method = request.method().as_str().to_owned();
        let uri = request.uri().to_string();
        let response = match (method.as_str(), uri.as_str()) {
            ("GET", "/apis") => json!({"kinds": []}),
            (
                "GET",
                "/apis/network.muak.dev/v1alpha1/links/link0?columns=1"
                | "/apis/network.muak.dev/v1alpha1/links/link0",
            ) => resource_value("link0"),
            ("GET", "/apis/network.muak.dev/v1alpha1/links?limit=100&columns=1&continue=tok") => {
                json!({
                    "items": [resource_value("link0")],
                    "resource_version": 2_u64,
                    "continue": null,
                })
            }
            _ => {
                return Err(ApiError::invalid_request(format!(
                    "unexpected {method} {uri}"
                )));
            }
        };

        json::response(StatusCode::OK, &response)
    }

    async fn metadata_reads(path: &Path) -> (usize, String, String, ListPage) {
        let mut raw_client = common::connect(path).await;
        let mut adapter = Adapter::new(&mut raw_client, TIMEOUT);
        let catalog = ops::catalog(&mut adapter).await.expect("catalog");
        let resource = ops::get_resource(
            &mut adapter,
            Target::new(API_VERSION, COLLECTION, "link0"),
            true,
        )
        .await
        .expect("get with columns");
        let plain = ops::get_resource(
            &mut adapter,
            Target::new(API_VERSION, COLLECTION, "link0"),
            false,
        )
        .await
        .expect("get plain");
        let page = ops::list_page(
            &mut adapter,
            API_VERSION,
            COLLECTION,
            100,
            true,
            Some("tok"),
        )
        .await
        .expect("list page");

        (
            catalog.kinds().len(),
            resource.name().to_owned(),
            plain.name().to_owned(),
            page,
        )
    }

    #[tokio::test]
    async fn catalog_get_and_list_page_emit_shared_paths() {
        // ARRANGE
        let server = TestServer::start(metadata_handler).await;

        // ACT
        let (catalog_count, resource_name, plain_name, page) = metadata_reads(server.path()).await;

        // ASSERT
        assert_eq!(catalog_count, 0);
        assert_eq!(resource_name, "link0");
        assert_eq!(plain_name, "link0");
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].name(), "link0");
        assert_eq!(page.resource_version, 2);
        assert_eq!(page.continue_token, None);
        server.abort().await;
    }

    async fn apply_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "POST" || request.uri().path() != "/apply" {
            return Err(ApiError::invalid_request("unexpected apply request"));
        }
        let content_type = request
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        if content_type.as_deref() != Some("application/toml") {
            return Err(ApiError::invalid_request("unexpected apply content type"));
        }
        let body = upload::read_body(request.into_body(), 1024).await?;
        if body != b"api_version = \"network.muak.dev/v1alpha1\"\n" {
            return Err(ApiError::invalid_request("unexpected apply body"));
        }
        let response = json!({
            "created": [
                {"api_version": API_VERSION, "kind": "Link", "name": "link0"},
                {"api_version": API_VERSION, "kind": "Link", "name": "link1"},
            ],
            "updated": [],
            "deleted": [],
            "resource_version": 7_u64,
        });

        json::response(StatusCode::OK, &response)
    }

    async fn apply_result(path: &Path) -> ApplyResult {
        let mut raw_client = common::connect(path).await;
        let mut adapter = Adapter::new(&mut raw_client, TIMEOUT);

        ops::apply(
            &mut adapter,
            b"api_version = \"network.muak.dev/v1alpha1\"\n",
        )
        .await
        .expect("apply")
    }

    #[tokio::test]
    async fn apply_sends_raw_toml_and_parses_change_lists() {
        // ARRANGE
        let server = TestServer::start(apply_handler).await;

        // ACT
        let result = apply_result(server.path()).await;

        // ASSERT
        assert_eq!(result.resource_version, 7);
        assert_eq!(
            result
                .created
                .iter()
                .map(|key| key.name.as_str())
                .collect::<Vec<_>>(),
            ["link0", "link1"]
        );
        assert_eq!(result.updated, Vec::new());
        assert_eq!(result.deleted, Vec::new());
        server.stop().await.expect("server stops");
    }

    async fn status_write(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let content_type = request
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        if content_type.as_deref() != Some("application/json") {
            return Err(ApiError::invalid_request("unexpected status content type"));
        }
        let body = upload::read_body(request.into_body(), 1024).await?;
        if body != br#"{"observed_generation":4,"status":{"ready":true}}"# {
            return Err(ApiError::invalid_request("unexpected status body"));
        }

        json::response(StatusCode::OK, &json!({"resource_version": 9_u64}))
    }

    async fn finalizers_write(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let content_type = request
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        if content_type.as_deref() != Some("application/json") {
            return Err(ApiError::invalid_request(
                "unexpected finalizers content type",
            ));
        }
        let body = upload::read_body(request.into_body(), 1024).await?;
        if body != br#"{"finalizers":["example.test/hold"]}"# {
            return Err(ApiError::invalid_request("unexpected finalizers body"));
        }

        json::response(StatusCode::OK, &json!({"resource_version": 10_u64}))
    }

    async fn write_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let method = request.method().as_str().to_owned();
        let uri = request.uri().to_string();
        match (method.as_str(), uri.as_str()) {
            (
                "PUT",
                "/apis/network.muak.dev/v1alpha1/links/link0/status?uid=3&resource_version=7",
            ) => status_write(request).await,
            (
                "PUT",
                "/apis/network.muak.dev/v1alpha1/links/link0/finalizers?uid=3&resource_version=7",
            ) => finalizers_write(request).await,
            (
                "DELETE",
                "/apis/network.muak.dev/v1alpha1/links/link0?uid=3&resource_version=7"
                | "/apis/network.muak.dev/v1alpha1/links/link0",
            ) => json::response(
                StatusCode::OK,
                &json!({
                    "api_version": API_VERSION,
                    "kind": "Link",
                    "name": "link0",
                }),
            ),
            _ => Err(ApiError::invalid_request(format!(
                "unexpected {method} {uri}"
            ))),
        }
    }

    async fn write_results(path: &Path) -> (u64, u64, ResourceKey, ResourceKey) {
        let mut raw_client = common::connect(path).await;
        let mut adapter = Adapter::new(&mut raw_client, TIMEOUT);
        let target = Target::new(API_VERSION, COLLECTION, "link0");
        let finalizers = [String::from("example.test/hold")];
        let status_version = ops::update_status(
            &mut adapter,
            target,
            precondition(),
            4,
            &json!({"ready": true}),
        )
        .await
        .expect("status update");
        let finalizers_version =
            ops::update_finalizers(&mut adapter, target, precondition(), &finalizers)
                .await
                .expect("finalizers update");
        let pinned_delete = ops::delete(&mut adapter, target, Some(precondition()))
            .await
            .expect("pinned delete");
        let plain_delete = ops::delete(&mut adapter, target, None)
            .await
            .expect("unpinned delete");

        (
            status_version,
            finalizers_version,
            pinned_delete,
            plain_delete,
        )
    }

    #[tokio::test]
    async fn writes_use_pinned_paths_and_parse_versions() {
        // ARRANGE
        let server = TestServer::start(write_handler).await;

        // ACT
        let outcomes = write_results(server.path()).await;

        // ASSERT
        assert_eq!(outcomes.0, 9);
        assert_eq!(outcomes.1, 10);
        assert_eq!(outcomes.2.kind, "Link");
        assert_eq!(outcomes.2.name, "link0");
        assert_eq!(outcomes.3, outcomes.2);
        server.abort().await;
    }

    fn paged_body(uri: &str) -> Value {
        if uri.contains("continue=next") {
            json!({
                "items": [resource_value("a")],
                "resource_version": 3_u64,
                "continue": null,
            })
        } else {
            json!({
                "items": [resource_value("b")],
                "resource_version": 2_u64,
                "continue": "next",
            })
        }
    }

    fn paged_handler(
        seen: Arc<Mutex<Vec<String>>>,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>>
    + Clone
    + Send
    + Sync
    + 'static {
        move |request| {
            let uri = request.uri().to_string();
            seen.lock().expect("lock seen uris").push(uri.clone());
            let body = paged_body(&uri);

            core::future::ready(json::response(StatusCode::OK, &body))
        }
    }

    async fn list_all_snapshot(
        path: &Path,
        seen: &Arc<Mutex<Vec<String>>>,
    ) -> (u64, Vec<String>, Vec<String>) {
        let mut raw_client = common::connect(path).await;
        let mut adapter = Adapter::new(&mut raw_client, TIMEOUT);
        let snapshot = ops::list_all(&mut adapter, API_VERSION, COLLECTION, true)
            .await
            .expect("list all");
        let uris = seen.lock().expect("lock seen uris").clone();
        let version = snapshot.resource_version;
        let names = snapshot
            .into_resources()
            .iter()
            .map(|resource| resource.name().to_owned())
            .collect();

        (version, names, uris)
    }

    #[tokio::test]
    async fn list_all_accumulates_pages_in_snapshot_key_order_with_shared_queries() {
        // ARRANGE
        let seen = Arc::new(Mutex::new(Vec::new()));
        let server = TestServer::start(paged_handler(Arc::clone(&seen))).await;

        // ACT
        let (version, names, uris) = list_all_snapshot(server.path(), &seen).await;

        // ASSERT
        assert_eq!(version, 2);
        assert_eq!(names, ["a", "b"]);
        assert_eq!(
            uris,
            [
                "/apis/network.muak.dev/v1alpha1/links?limit=100&columns=1",
                "/apis/network.muak.dev/v1alpha1/links?limit=100&columns=1&continue=next",
            ]
        );
        server.abort().await;
    }

    fn repeated_handler(
        calls: Arc<AtomicUsize>,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>>
    + Clone
    + Send
    + Sync
    + 'static {
        move |_request| {
            let _previous = calls.fetch_add(1, Ordering::SeqCst);
            let body = json!({
                "items": [],
                "resource_version": 1_u64,
                "continue": "same",
            });

            core::future::ready(json::response(StatusCode::OK, &body))
        }
    }

    async fn repeated_list_error(path: &Path) -> ApiError {
        let mut raw_client = common::connect(path).await;
        let mut adapter = Adapter::new(&mut raw_client, TIMEOUT);

        ops::list_all(&mut adapter, API_VERSION, COLLECTION, false)
            .await
            .map(|_snapshot| ())
            .map_err(reconcile::flatten_error)
            .expect_err("repeated token must fail")
    }

    #[tokio::test]
    async fn list_all_rejects_repeated_continue_tokens() {
        // ARRANGE
        let calls = Arc::new(AtomicUsize::new(0));
        let server = TestServer::start(repeated_handler(Arc::clone(&calls))).await;

        // ACT
        let error = repeated_list_error(server.path()).await;

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
        assert!(error.message().contains("repeated continue token"));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        server.abort().await;
    }

    fn json_body_handler(
        body: Value,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>>
    + Clone
    + Send
    + Sync
    + 'static {
        move |_request| {
            let body = body.clone();

            core::future::ready(json::response(StatusCode::OK, &body))
        }
    }

    async fn list_error_with_body(body: Value) -> ApiError {
        let server = TestServer::start(json_body_handler(body)).await;
        let mut raw_client = common::connect(server.path()).await;
        let mut adapter = Adapter::new(&mut raw_client, TIMEOUT);
        let error = ops::list_all(&mut adapter, API_VERSION, COLLECTION, false)
            .await
            .map(|_snapshot| ())
            .map_err(reconcile::flatten_error)
            .expect_err("malformed page must fail");
        server.abort().await;

        error
    }

    fn malformed_cases() -> [(Value, &'static str); 4] {
        [
            (json!([]), "JSON object"),
            (json!({"resource_version": 1_u64}), "missing field `items`"),
            (
                json!({"items": [], "resource_version": 1_u64, "continue": 7_u64}),
                "field `continue` must be a string or null",
            ),
            (
                json!({"items": [{"name": "link0"}], "resource_version": 1_u64}),
                "missing string field `api_version`",
            ),
        ]
    }

    async fn assert_malformed_pages() -> usize {
        let cases = malformed_cases();
        let expected = cases.len();
        for (body, message) in cases {
            let error = list_error_with_body(body).await;
            assert_eq!(error.code(), Code::InvalidRequest);
            assert!(error.message().contains(message), "{}", error.message());
        }

        expected
    }

    #[tokio::test]
    async fn list_all_rejects_malformed_pages() {
        // ARRANGE
        let expected = malformed_cases().len();

        // ACT
        let checked = assert_malformed_pages().await;

        // ASSERT
        assert_eq!(checked, expected);
    }

    fn counting_handler(
        calls: Arc<AtomicUsize>,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>>
    + Clone
    + Send
    + Sync
    + 'static {
        move |_request| {
            let _previous = calls.fetch_add(1, Ordering::SeqCst);

            core::future::ready(Err(ApiError::invalid_request("unexpected request")))
        }
    }

    async fn unsafe_errors(path: &Path) -> Vec<ApiError> {
        let mut raw_client = common::connect(path).await;
        let mut adapter = Adapter::new(&mut raw_client, TIMEOUT);
        let bad_name = Target::new(API_VERSION, COLLECTION, "bad name");
        let bad_version = Target::new("network.muak.dev/v1alpha1/extra", COLLECTION, "link0");
        let bad_collection = Target::new(API_VERSION, "links?watch=1", "");
        let results = [
            ops::get_resource(&mut adapter, bad_name, false)
                .await
                .map(|_resource| ()),
            ops::get_resource(&mut adapter, bad_version, false)
                .await
                .map(|_resource| ()),
            ops::list_page(
                &mut adapter,
                API_VERSION,
                COLLECTION,
                100,
                false,
                Some("a&b"),
            )
            .await
            .map(|_page| ()),
            ops::delete(&mut adapter, bad_name, None)
                .await
                .map(|_key| ()),
            ops::update_status(&mut adapter, bad_name, precondition(), 1, &json!({}))
                .await
                .map(|_version| ()),
            ops::watch(&mut adapter, bad_collection, 0)
                .await
                .map(|_lines| ()),
        ];

        results
            .into_iter()
            .map(|result| {
                result
                    .map_err(reconcile::flatten_error)
                    .expect_err("unsafe token must fail")
            })
            .collect()
    }

    #[tokio::test]
    async fn unsafe_tokens_reject_before_sending_requests() {
        // ARRANGE
        let calls = Arc::new(AtomicUsize::new(0));
        let server = TestServer::start(counting_handler(Arc::clone(&calls))).await;

        // ACT
        let errors = unsafe_errors(server.path()).await;

        // ASSERT
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(
            errors
                .iter()
                .all(|error| error.code() == Code::InvalidRequest)
        );
        assert!(
            errors
                .iter()
                .all(|error| error.message().contains("invalid"))
        );
        server.abort().await;
    }

    fn error_cases() -> &'static [(StatusCode, &'static str, Code, ExpectedMessage)] {
        &[
            (
                StatusCode::BAD_REQUEST,
                r#"{"reason":"BadRequest","message":"bad query"}"#,
                Code::InvalidRequest,
                ExpectedMessage::Contains(&["BadRequest: bad query"]),
            ),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                r#"{"reason":"Invalid","message":"Link test-dummy0: mtu: OutOfRange","details":{"document":"Link test-dummy0","errors":[{"field":"mtu","reason":"OutOfRange"}]}}"#,
                Code::InvalidRequest,
                ExpectedMessage::Contains(&[
                    "Invalid: Link",
                    "document: Link test-dummy0",
                    "mtu: OutOfRange",
                ]),
            ),
            (
                StatusCode::NOT_FOUND,
                r#"{"reason":"NotFound","message":"resource not found"}"#,
                Code::NotFound,
                ExpectedMessage::Contains(&["NotFound: resource not found"]),
            ),
            (
                StatusCode::CONFLICT,
                r#"{"reason":"Conflict","message":"conflict with stored resource 1 at version 2","details":{"uid":1,"resource_version":2}}"#,
                Code::Conflict,
                ExpectedMessage::Contains(&["Conflict: conflict", "uid: 1", "resource_version: 2"]),
            ),
            (
                StatusCode::FORBIDDEN,
                r#"{"reason":"Forbidden","message":"forbidden"}"#,
                Code::PermissionDenied,
                ExpectedMessage::Contains(&["Forbidden: forbidden"]),
            ),
            (
                StatusCode::GONE,
                r#"{"reason":"Gone","message":"watch history is no longer available"}"#,
                Code::InvalidRequest,
                ExpectedMessage::Contains(&["Gone: watch history"]),
            ),
            (
                StatusCode::PAYLOAD_TOO_LARGE,
                r#"{"reason":"RequestTooLarge","message":"request body too large"}"#,
                Code::RequestTooLarge,
                ExpectedMessage::Contains(&["RequestTooLarge: request body too large"]),
            ),
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"reason":"Internal","message":"internal error"}"#,
                Code::Internal,
                ExpectedMessage::Contains(&["Internal: internal error"]),
            ),
            (
                StatusCode::BAD_GATEWAY,
                "gateway unavailable",
                Code::Internal,
                ExpectedMessage::Exact("HTTP 502: gateway unavailable"),
            ),
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "",
                Code::Internal,
                ExpectedMessage::Exact("HTTP 500"),
            ),
            (
                StatusCode::NOT_FOUND,
                r#"{"reason":"NotFound"}"#,
                Code::NotFound,
                ExpectedMessage::Exact("HTTP 404: NotFound"),
            ),
            (
                StatusCode::BAD_REQUEST,
                r#"{"message":"  bad input  "}"#,
                Code::InvalidRequest,
                ExpectedMessage::Exact("HTTP 400: bad input"),
            ),
        ]
    }

    fn raw_response_handler(
        status: StatusCode,
        body: &'static str,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>>
    + Clone
    + Send
    + Sync
    + 'static {
        move |_request| {
            let response = Response::builder()
                .status(status)
                .body(Body::Full(Bytes::from_static(body.as_bytes())))
                .expect("error response");

            core::future::ready(Ok(response))
        }
    }

    async fn apply_error(status: StatusCode, body: &'static str) -> ApiError {
        let server = TestServer::start(raw_response_handler(status, body)).await;
        let mut raw_client = common::connect(server.path()).await;
        let mut adapter = Adapter::new(&mut raw_client, TIMEOUT);
        let error = ops::apply(&mut adapter, b"")
            .await
            .map(|_result| ())
            .map_err(reconcile::flatten_error)
            .expect_err("non-success status must fail");
        server.abort().await;

        error
    }

    fn assert_error_message(status: StatusCode, error: &ApiError, expected: ExpectedMessage) {
        let message = error.message();
        match expected {
            ExpectedMessage::Exact(expected) => {
                assert_eq!(message, expected, "status {}", status.as_u16());
            }
            ExpectedMessage::Contains(parts) => {
                assert!(
                    parts.iter().all(|text| message.contains(text)),
                    "status {}: {}",
                    status.as_u16(),
                    message
                );
            }
        }
    }

    async fn assert_error_responses() -> usize {
        let cases = error_cases();
        let expected_count = cases.len();
        for &(status, body, code, expected) in cases {
            let error = apply_error(status, body).await;
            assert_eq!(error.code(), code, "status {}", status.as_u16());
            assert_error_message(status, &error, expected);
        }

        expected_count
    }

    #[tokio::test]
    async fn error_responses_map_statuses_and_format_envelopes() {
        // ARRANGE
        let expected = error_cases().len();

        // ACT
        let checked = assert_error_responses().await;

        // ASSERT
        assert_eq!(checked, expected);
    }

    async fn watch_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "GET"
            || request.uri().path() != "/apis/network.muak.dev/v1alpha1/links"
            || request.uri().query() != Some("watch=1&from=5")
        {
            return Err(ApiError::invalid_request("unexpected watch request"));
        }
        let (tx, rx) = mpsc::channel(4);
        tokio::spawn(async move {
            let _sent = tx.send(Bytes::from_static(b"{\"type\":\"added\"}\n")).await;
            let _sent = tx
                .send(Bytes::from_static(b"{\"type\":\"modified\"}\r\n"))
                .await;
        });

        Ok(ndjson::response(rx))
    }

    #[tokio::test]
    async fn watch_returns_raw_lines_with_original_line_endings() {
        // ARRANGE
        let server = TestServer::start(watch_handler).await;

        // ACT
        let mut raw_client = common::connect(server.path()).await;
        let mut adapter = Adapter::new(&mut raw_client, TIMEOUT);
        let mut lines = ops::watch(
            &mut adapter,
            Target::new(API_VERSION, COLLECTION, "ignored"),
            5,
        )
        .await
        .expect("watch");
        let first = lines.next_line().await.expect("first line");
        let second = lines.next_line().await.expect("second line");
        let end = lines.next_line().await.expect("end of stream");

        // ASSERT
        assert_eq!(first.as_deref(), Some("{\"type\":\"added\"}"));
        assert_eq!(second.as_deref(), Some("{\"type\":\"modified\"}\r"));
        assert_eq!(end, None);
        server.abort().await;
    }

    #[tokio::test]
    async fn watch_decodes_error_envelopes() {
        // ARRANGE
        let server = TestServer::start(raw_response_handler(
            StatusCode::GONE,
            r#"{"reason":"Gone","message":"watch history is no longer available"}"#,
        ))
        .await;

        // ACT
        let mut raw_client = common::connect(server.path()).await;
        let mut adapter = Adapter::new(&mut raw_client, TIMEOUT);
        let error = ops::watch(
            &mut adapter,
            Target::new(API_VERSION, COLLECTION, "ignored"),
            0,
        )
        .await
        .map(|_lines| ())
        .map_err(reconcile::flatten_error)
        .expect_err("gone watch must fail");

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
        assert!(error.message().contains("Gone: watch history"));
        server.abort().await;
    }

    async fn stalled_body_handler(_request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            let _tx = tx;
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let mut response = Response::new(Body::Lines(Lines::new(rx)));
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        Ok(response)
    }

    #[tokio::test]
    async fn buffered_calls_time_out_across_response_body_reads() {
        // ARRANGE
        let server = TestServer::start(stalled_body_handler).await;

        // ACT
        let mut raw_client = common::connect(server.path()).await;
        let mut adapter = Adapter::new(&mut raw_client, Duration::from_millis(20));
        let error = ops::catalog(&mut adapter)
            .await
            .map(|_catalog| ())
            .map_err(reconcile::flatten_error)
            .expect_err("stalled body must time out");

        // ASSERT
        assert_eq!(error.code(), Code::Timeout);
        assert_eq!(error.message(), "request timed out");
        server.abort().await;
    }

    async fn delayed_watch_handler(
        _request: Request<Incoming>,
    ) -> Result<Response<Body>, ApiError> {
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            let _sent = tx
                .send(Bytes::from_static(
                    b"{\"type\":\"bookmark\",\"resource_version\":3}\n",
                ))
                .await;
        });

        Ok(ndjson::response(rx))
    }

    #[tokio::test]
    async fn watch_does_not_apply_the_buffered_call_timeout_to_the_stream() {
        // ARRANGE
        let server = TestServer::start(delayed_watch_handler).await;

        // ACT
        let mut raw_client = common::connect(server.path()).await;
        let mut adapter = Adapter::new(&mut raw_client, Duration::from_millis(10));
        let mut lines = ops::watch(
            &mut adapter,
            Target::new(API_VERSION, COLLECTION, "ignored"),
            0,
        )
        .await
        .expect("watch");
        let line = tokio::time::timeout(TIMEOUT, lines.next_line())
            .await
            .expect("line wait timed out")
            .expect("line");

        // ASSERT
        assert_eq!(
            line.as_deref(),
            Some("{\"type\":\"bookmark\",\"resource_version\":3}")
        );
        server.abort().await;
    }
}
