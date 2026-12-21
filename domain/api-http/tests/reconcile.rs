//! Integration tests for typed reconcile client paging and writes.

extern crate alloc;

mod common;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::future::Ready;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use core::time::Duration;
    use std::sync::Mutex;

    use api::error::{ApiError, Code};
    use api_http::client::reconcile;
    use api_http::json;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use serde_json::json;

    use crate::common::{self, TestServer};

    const API_VERSION: &str = "network.muak.dev/v1alpha1";
    const COLLECTION: &str = "links";
    const TIMEOUT: Duration = Duration::from_secs(2);

    fn paged_body(uri: &str) -> serde_json::Value {
        if uri.contains("continue=next") {
            json!({"items": [{"name": "b"}], "resource_version": 3_u64, "continue": null})
        } else {
            json!({"items": [{"name": "a"}], "resource_version": 2_u64, "continue": "next"})
        }
    }

    fn paged_handler(
        seen: Arc<Mutex<Vec<String>>>,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<api_http::body::Body>, ApiError>>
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

    #[tokio::test]
    async fn list_all_accumulates_pages_in_order_with_literal_queries() {
        // ARRANGE
        let seen = Arc::new(Mutex::new(Vec::new()));
        let server = TestServer::start(paged_handler(Arc::clone(&seen))).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        let items = tokio::time::timeout(
            TIMEOUT,
            reconcile::list_all(&mut client, API_VERSION, COLLECTION, true, TIMEOUT),
        )
        .await
        .expect("list timed out")
        .expect("list succeeds");
        let seen = seen.lock().expect("lock seen uris").clone();

        // ASSERT
        assert_eq!(items, vec![json!({"name": "a"}), json!({"name": "b"})]);
        assert_eq!(
            seen,
            [
                "/apis/network.muak.dev/v1alpha1/links?limit=100&columns=1",
                "/apis/network.muak.dev/v1alpha1/links?limit=100&columns=1&continue=next"
            ]
        );
        server.stop().await.expect("server stops");
    }

    fn repeated_handler(
        calls: Arc<AtomicUsize>,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<api_http::body::Body>, ApiError>>
    + Clone
    + Send
    + Sync
    + 'static {
        move |_request| {
            let _previous = calls.fetch_add(1, Ordering::SeqCst);
            let body = json!({"items": [], "resource_version": 1_u64, "continue": "same"});

            core::future::ready(json::response(StatusCode::OK, &body))
        }
    }

    #[tokio::test]
    async fn list_all_rejects_repeated_continue_tokens() {
        // ARRANGE
        let calls = Arc::new(AtomicUsize::new(0));
        let server = TestServer::start(repeated_handler(Arc::clone(&calls))).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        let result = tokio::time::timeout(
            TIMEOUT,
            reconcile::list_all(&mut client, API_VERSION, COLLECTION, false, TIMEOUT),
        )
        .await
        .expect("list timed out");

        // ASSERT
        let error = result.expect_err("repeated token must fail");
        assert_eq!(error.code(), Code::InvalidRequest);
        assert!(error.message().contains("repeated continue token"));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        server.stop().await.expect("server stops");
    }

    async fn single_response_handler(
        _request: Request<Incoming>,
    ) -> Result<Response<api_http::body::Body>, ApiError> {
        json::response(StatusCode::OK, &json!({"resource_version": 9_u64}))
    }

    #[tokio::test]
    async fn update_status_and_finalizers_return_resource_version() {
        // ARRANGE
        let server = TestServer::start(single_response_handler).await;
        let mut client = common::connect(server.path()).await;
        let status = json!({"ready": true});
        let finalizers = [String::from("example.test/hold")];

        // ACT
        let target = reconcile::Target {
            api_version: API_VERSION,
            collection: COLLECTION,
            name: "link0",
        };
        let pins = reconcile::Pins {
            uid: 3,
            resource_version: 7,
        };
        let status_response =
            reconcile::update_status(&mut client, target, pins, 4, &status, TIMEOUT)
                .await
                .expect("status update");
        let finalizers_response =
            reconcile::update_finalizers(&mut client, target, pins, &finalizers, TIMEOUT)
                .await
                .expect("finalizers update");

        // ASSERT
        assert_eq!(status_response, json!({"resource_version": 9_u64}));
        assert_eq!(finalizers_response, json!({"resource_version": 9_u64}));
        server.stop().await.expect("server stops");
    }

    async fn malformed_handler(
        _request: Request<Incoming>,
    ) -> Result<Response<api_http::body::Body>, ApiError> {
        json::response(StatusCode::OK, &json!({"items": "bad", "continue": null}))
    }

    #[tokio::test]
    async fn list_all_rejects_malformed_pages() {
        // ARRANGE
        let server = TestServer::start(malformed_handler).await;
        let mut client = common::connect(server.path()).await;

        // ACT
        let result = tokio::time::timeout(
            TIMEOUT,
            reconcile::list_all(&mut client, API_VERSION, COLLECTION, false, TIMEOUT),
        )
        .await
        .expect("list timed out");

        // ASSERT
        let error = result.expect_err("malformed page must fail");
        assert_eq!(error.code(), Code::InvalidRequest);
        assert!(error.message().contains("missing items array"), "{error}");
        server.abort().await;
    }
}
