//! HTTP/2 Unix socket integration tests for granola-api-http.

mod common;

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use api::error::{ApiError, Code};
    use api::log::{
        Entries as ApiEntries, Entry as ApiEntry, Level as ApiLevel, Stream as ApiStream,
    };
    use api::route::Method;
    use api::service::{Health as ApiHealth, List as ApiList, Status as ApiStatus};
    use api_http::body::Body;
    use api_http::client::Client;
    use granola_api::Health;
    use granola_api::log::{Level, Stream};
    use granola_api::service::Status;
    use granola_api_io::{Entry, Snapshot, State};
    use hyper::header::CONTENT_TYPE;
    use hyper::{Request, StatusCode};
    use tokio::sync::watch;

    use super::common::{self, FakeSource, TestServer};

    const REQUEST_TIMEOUT: Duration = Duration::from_secs(1);

    async fn fetch_error(
        client: &mut Client,
        method: Method,
        path: &str,
    ) -> (StatusCode, ApiError) {
        // ARRANGE
        let request = api_http::client::empty_request(method, path).expect("build request");

        // ACT
        let response = client.send(request).await.expect("send request");
        let status = response.status();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let error = api_http::json::expect::<ApiEntries>(response)
            .await
            .expect_err("expected error response");

        // ASSERT
        assert_eq!(content_type.as_deref(), Some("application/json"));

        (status, error)
    }

    fn assert_error(status: StatusCode, error: &ApiError, code: Code) {
        assert_eq!(status.as_u16(), code.http_status());
        assert_eq!(error.code(), code);
    }

    #[tokio::test]
    async fn logs_filter_tail_and_mapping_preserve_order() {
        // ARRANGE
        let source = FakeSource::new(vec![
            common::entry("alpha", "first", 1),
            common::entry("beta", "second", 2),
            common::entry("alpha", "third", 3),
            common::entry("alpha", "fourth", 4),
        ]);
        let server = TestServer::start(source, Snapshot::new());
        let mut client = server.client().await;

        // ACT
        let all: ApiEntries = client
            .call(
                api_http::client::empty_request(Method::Get, "/v1/logs").unwrap(),
                REQUEST_TIMEOUT,
            )
            .await
            .unwrap();
        let filtered: ApiEntries = client
            .call(
                api_http::client::empty_request(Method::Get, "/v1/logs?service=alpha").unwrap(),
                REQUEST_TIMEOUT,
            )
            .await
            .unwrap();
        let tailed: ApiEntries = client
            .call(
                api_http::client::empty_request(Method::Get, "/v1/logs?service=alpha&tail=2")
                    .unwrap(),
                REQUEST_TIMEOUT,
            )
            .await
            .unwrap();
        let empty_filter: ApiEntries = client
            .call(
                api_http::client::empty_request(Method::Get, "/v1/logs?service=&tail=0").unwrap(),
                REQUEST_TIMEOUT,
            )
            .await
            .unwrap();

        // ASSERT
        assert_eq!(messages(&all), ["first", "second", "third", "fourth"]);
        assert_eq!(messages(&filtered), ["first", "third", "fourth"]);
        assert_eq!(messages(&tailed), ["third", "fourth"]);
        assert_eq!(messages(&empty_filter), messages(&all));
        let first = all.entries.first().expect("entry");
        assert_eq!(first.timestamp, 1);
        assert_eq!(first.service, "alpha");
        assert_eq!(first.stream, ApiStream::Stdout);
        assert_eq!(first.level, ApiLevel::Info);
    }

    fn messages(entries: &ApiEntries) -> Vec<&str> {
        entries
            .entries
            .iter()
            .map(|entry| entry.message.as_str())
            .collect()
    }

    #[tokio::test]
    async fn logs_maps_stderr_warn_and_rejects_strict_query_errors() {
        // ARRANGE
        let source = FakeSource::new(vec![Entry {
            timestamp_nanos: 9,
            service: "svc".to_owned(),
            stream: Stream::Stderr,
            level: Level::Warn,
            message: "warned".to_owned(),
        }]);
        let server = TestServer::start(source, Snapshot::new());
        let mut client = server.client().await;

        // ACT
        let entries: ApiEntries = client
            .call(
                api_http::client::empty_request(Method::Get, "/v1/logs").unwrap(),
                REQUEST_TIMEOUT,
            )
            .await
            .unwrap();
        let (unknown_status, unknown) =
            fetch_error(&mut client, Method::Get, "/v1/logs?unknown=1").await;
        let (escape_status, escape) =
            fetch_error(&mut client, Method::Get, "/v1/logs?service=%ZZ").await;
        let (trailing_status, trailing) =
            fetch_error(&mut client, Method::Get, "/v1/logs?service=%").await;
        let (duplicate_status, duplicate) =
            fetch_error(&mut client, Method::Get, "/v1/logs?tail=1&tail=2").await;
        let (tail_status, tail) = fetch_error(&mut client, Method::Get, "/v1/logs?tail=abc").await;

        // ASSERT
        assert_eq!(entries.entries[0].stream, ApiStream::Stderr);
        assert_eq!(entries.entries[0].level, ApiLevel::Warn);
        assert_error(unknown_status, &unknown, Code::InvalidRequest);
        assert_error(escape_status, &escape, Code::InvalidRequest);
        assert_error(trailing_status, &trailing, Code::InvalidRequest);
        assert_error(duplicate_status, &duplicate, Code::InvalidRequest);
        assert_error(tail_status, &tail, Code::InvalidRequest);
    }

    #[tokio::test]
    async fn follow_streams_live_entries_with_service_filter() {
        // ARRANGE
        let (source, live) = FakeSource::live(Vec::new(), 16);
        let server = TestServer::start(source, Snapshot::new());
        let mut client = server.client().await;
        let request =
            api_http::client::empty_request(Method::Get, "/v1/logs/follow?service=wanted")
                .expect("build request");

        // ACT
        let response = client.send(request).await.expect("start follow");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("application/x-ndjson")
        );
        let mut lines = api_http::ndjson::expect(response).await.expect("ndjson");
        live.send(common::entry("other", "ignored", 1));
        live.send(common::entry("wanted", "first", 2));
        live.send(common::entry("wanted", "second", 3));

        // ASSERT
        let first = tokio::time::timeout(REQUEST_TIMEOUT, lines.next::<ApiEntry>())
            .await
            .expect("timed out")
            .expect("stream decode")
            .expect("entry");
        let second = tokio::time::timeout(REQUEST_TIMEOUT, lines.next::<ApiEntry>())
            .await
            .expect("timed out")
            .expect("stream decode")
            .expect("entry");
        assert_eq!(first.service, "wanted");
        assert_eq!(first.message, "first");
        assert_eq!(second.message, "second");
    }

    #[tokio::test]
    async fn follow_skips_lagged_entries_and_end_streams_on_close() {
        // ARRANGE
        let (source, live) = FakeSource::live(Vec::new(), 1);
        let server = TestServer::start(source, Snapshot::new());
        let mut client = server.client().await;
        let response = client
            .send(api_http::client::empty_request(Method::Get, "/v1/logs/follow").unwrap())
            .await
            .expect("start follow");
        let mut lines = api_http::ndjson::expect(response).await.expect("ndjson");

        // ACT
        live.send(common::entry("svc", "first", 1));
        live.send(common::entry("svc", "second", 2));
        live.send(common::entry("svc", "third", 3));
        let received = tokio::time::timeout(REQUEST_TIMEOUT, lines.next::<ApiEntry>())
            .await
            .expect("timed out")
            .expect("stream decode")
            .expect("entry");
        live.close();
        let closed = tokio::time::timeout(REQUEST_TIMEOUT, lines.next::<ApiEntry>())
            .await
            .expect("timed out")
            .expect("stream decode");

        // ASSERT
        assert_eq!(received.message, "third");
        assert!(closed.is_none());
    }

    #[tokio::test]
    async fn follow_missing_subscription_returns_json_internal_error() {
        // ARRANGE
        let server = TestServer::start(FakeSource::new(Vec::new()), Snapshot::new());
        let mut client = server.client().await;

        // ACT
        let (status, error) = fetch_error(&mut client, Method::Get, "/v1/logs/follow").await;

        // ASSERT
        assert_error(status, &error, Code::Internal);
        assert_eq!(error.message(), "Failed to subscribe to log stream");
    }

    #[tokio::test]
    async fn services_return_latest_snapshot_and_preserve_present_empty_message() {
        // ARRANGE
        let initial = vec![
            common::state("beta", Status::Ready, Some("")),
            common::state("alpha", Status::Failed, None),
        ];
        let (status_tx, status_rx) = watch::channel(initial);
        let server = TestServer::start_watch(FakeSource::new(Vec::new()), status_rx);
        let mut client = server.client().await;
        let updated = vec![State {
            name: "alpha".to_owned(),
            status: Status::Stopping,
            restarts: 2,
            pid: None,
            health: Some(Health::Degraded),
            last_message: Some("shutting down".to_owned()),
        }];

        // ACT
        let first: ApiList = client
            .call(
                api_http::client::empty_request(Method::Get, "/v1/services").unwrap(),
                REQUEST_TIMEOUT,
            )
            .await
            .unwrap();
        drop(status_tx.send(updated));
        let second: ApiList = client
            .call(
                api_http::client::empty_request(Method::Get, "/v1/services").unwrap(),
                REQUEST_TIMEOUT,
            )
            .await
            .unwrap();

        // ASSERT
        assert_eq!(
            first
                .states
                .iter()
                .map(|state| state.name.as_str())
                .collect::<Vec<_>>(),
            ["beta", "alpha"]
        );
        assert_eq!(first.states[0].last_message.as_deref(), Some(""));
        assert_eq!(first.states[1].last_message, None);
        assert_eq!(second.states.len(), 1);
        assert_eq!(second.states[0].status, ApiStatus::Stopping);
        assert_eq!(second.states[0].restarts, 2);
        assert_eq!(second.states[0].pid, None);
        assert_eq!(second.states[0].health, Some(ApiHealth::Degraded));
        assert_eq!(
            second.states[0].last_message.as_deref(),
            Some("shutting down")
        );
    }

    #[tokio::test]
    async fn routes_return_json_404_and_405_errors() {
        // ARRANGE
        let server = TestServer::start(FakeSource::new(Vec::new()), Snapshot::new());
        let mut client = server.client().await;

        // ACT
        let (process_status, process) =
            fetch_error(&mut client, Method::Get, "/v1/processes").await;
        let (unknown_status, unknown) =
            fetch_error(&mut client, Method::Get, "/v1/does-not-exist").await;
        let (method_status, method_error) =
            fetch_error(&mut client, Method::Post, "/v1/logs").await;
        let patch_request = Request::builder()
            .method("PATCH")
            .uri("/v1/logs")
            .body(Body::Empty)
            .expect("build PATCH request");
        let patch_response = client
            .send(patch_request)
            .await
            .expect("send PATCH request");
        let patch_status = patch_response.status();
        let patch_error = api_http::json::expect::<ApiEntries>(patch_response)
            .await
            .expect_err("expected JSON error response");
        let (version_status, version_error) =
            fetch_error(&mut client, Method::Post, "/v1/version").await;
        let (vms_status, vms_error) = fetch_error(&mut client, Method::Delete, "/v1/vms").await;
        let (services_query_status, services_query) =
            fetch_error(&mut client, Method::Get, "/v1/services?unexpected=1").await;
        let (follow_query_status, follow_query) =
            fetch_error(&mut client, Method::Get, "/v1/logs/follow?unknown=1").await;

        // ASSERT
        assert_error(process_status, &process, Code::NotFound);
        assert_error(unknown_status, &unknown, Code::NotFound);
        assert_error(method_status, &method_error, Code::MethodNotAllowed);
        assert_eq!(patch_status.as_u16(), Code::NotFound.http_status());
        assert_eq!(patch_error.code(), Code::NotFound);
        assert_error(version_status, &version_error, Code::NotFound);
        assert_error(vms_status, &vms_error, Code::NotFound);
        assert_error(services_query_status, &services_query, Code::InvalidRequest);
        assert_error(follow_query_status, &follow_query, Code::InvalidRequest);
    }
}
