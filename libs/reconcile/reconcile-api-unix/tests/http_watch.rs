//! HTTP/2 watch streaming tests over a Unix socket.

pub mod common;

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use hyper::StatusCode;
    use reconcile_api::api::{Limits, WatchPolicy};
    use serde_json::{Value, json};
    use tokio::time::Instant;

    use super::common::{
        API_VERSION_STR, Client, LineStream, TestServer, api, api_with, apply_body,
        collect_response, document, fixed_clock, read_ndjson, send,
    };

    fn batch(prefix: &str, count: usize) -> Vec<u8> {
        let documents = (0..count)
            .map(|index| {
                document(
                    API_VERSION_STR,
                    "Test",
                    &format!("{prefix}{index:04}"),
                    json!({ "value": 1_u64 }),
                )
            })
            .collect::<Vec<_>>();

        apply_body(&documents)
    }

    fn values(lines: &[String]) -> Vec<Value> {
        lines
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    async fn read_rest(lines: &mut LineStream, timeout: Duration) -> Vec<String> {
        let mut rest = Vec::new();
        while let Some(line) = lines.next_line(timeout).await {
            rest.push(line);
        }

        rest
    }

    async fn delayed_apply(mut writer: Client, body: Vec<u8>) -> super::common::HttpResponse {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let response = writer.request("POST", "/apply", Some(body)).await;

        collect_response(response).await
    }

    fn has_added_line(lines: &[Value], name: &str) -> bool {
        lines.iter().any(|line| {
            let event_type = line.get("type").and_then(Value::as_str);
            let resource_name = line
                .get("resource")
                .and_then(|resource| resource.get("name"))
                .and_then(Value::as_str);

            event_type == Some("added") && resource_name == Some(name)
        })
    }

    fn bookmark_count(lines: &[Value]) -> usize {
        lines
            .iter()
            .filter(|line| line.get("type") == Some(&json!("bookmark")))
            .count()
    }

    #[tokio::test]
    async fn watch_replays_events_then_bookmark_and_ends_at_max_lifetime() {
        // ARRANGE
        let policy = WatchPolicy {
            heartbeat: Duration::from_secs(30),
            max_lifetime: Duration::from_millis(150),
        };
        let api = api().with_watch_policy(policy);
        let seeded = apply_body(&[
            document(API_VERSION_STR, "Test", "a", json!({ "value": 1_u64 })),
            document(API_VERSION_STR, "Test", "b", json!({ "value": 2_u64 })),
        ]);
        assert_eq!(
            api.apply(&seeded).unwrap().get("resource_version"),
            Some(&json!(2_u64))
        );
        let server = TestServer::start(api);
        let mut client = Client::connect(&server).await;
        let started = Instant::now();

        // ACT
        let response = client
            .request("GET", "/apis/muak.dev/v1/tests?watch=1&from=0", None)
            .await;
        let status = response.status();
        let content_type = response
            .headers()
            .get(hyper::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let lines = read_ndjson(response, Duration::from_secs(2)).await;
        let elapsed = started.elapsed();

        // ASSERT
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("application/x-ndjson"));
        let parsed = values(&lines);
        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed[0].get("type"), Some(&json!("added")));
        assert_eq!(
            parsed[0]
                .get("resource")
                .and_then(|resource| resource.get("name")),
            Some(&json!("a"))
        );
        assert_eq!(parsed[1].get("type"), Some(&json!("added")));
        assert_eq!(
            parsed[1]
                .get("resource")
                .and_then(|resource| resource.get("name")),
            Some(&json!("b"))
        );
        assert_eq!(
            parsed[2],
            json!({ "type": "bookmark", "resource_version": 2_u64 })
        );
        assert_eq!(
            parsed[3],
            json!({ "type": "bookmark", "resource_version": 2_u64 })
        );
        assert!(elapsed >= Duration::from_millis(100));
        assert!(elapsed < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn watch_stale_from_returns_gone_json_error() {
        // ARRANGE
        let api = api();
        let seeded = batch("r", 1030);
        assert_eq!(
            api.apply(&seeded).unwrap().get("resource_version"),
            Some(&json!(1030_u64))
        );
        let server = TestServer::start(api);

        // ACT
        let response = send(
            &server,
            "GET",
            "/apis/muak.dev/v1/tests?watch=1&from=1",
            None,
        )
        .await;

        // ASSERT
        assert_eq!(response.status, StatusCode::GONE);
        assert_eq!(response.content_type.as_deref(), Some("application/json"));
        let value = response.json();
        assert_eq!(value.get("reason"), Some(&json!("Gone")));
    }

    #[tokio::test]
    async fn watch_streams_live_event_and_heartbeats_until_max_lifetime() {
        // ARRANGE
        let policy = WatchPolicy {
            heartbeat: Duration::from_millis(50),
            max_lifetime: Duration::from_millis(500),
        };
        let api = api_with(fixed_clock, policy, Limits::default());
        let server = TestServer::start(api);
        let mut watcher = Client::connect(&server).await;
        let writer = Client::connect(&server).await;
        let started = Instant::now();
        let response = watcher
            .request("GET", "/apis/muak.dev/v1/tests?watch=1&from=0", None)
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(hyper::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("application/x-ndjson")
        );
        let mut lines = LineStream::new(response.into_body());
        let initial = lines.next_line(Duration::from_secs(2)).await.unwrap();
        let apply = apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "live",
            json!({ "value": 3_u64 }),
        )]);

        // ACT
        let apply_task = tokio::spawn(delayed_apply(writer, apply));
        let rest = read_rest(&mut lines, Duration::from_secs(2)).await;
        let applied = apply_task.await.unwrap();
        let elapsed = started.elapsed();

        // ASSERT
        assert_eq!(applied.status, StatusCode::OK);
        assert_eq!(
            serde_json::from_str::<Value>(&initial).unwrap(),
            json!({ "type": "bookmark", "resource_version": 0_u64 })
        );
        let parsed = values(&rest);
        assert!(has_added_line(&parsed, "live"));
        assert!(bookmark_count(&parsed) >= 2);
        assert!(elapsed >= Duration::from_millis(400));
        assert!(elapsed < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn watch_mid_stream_resync_closes_without_a_trailing_bookmark() {
        // ARRANGE
        let policy = WatchPolicy {
            heartbeat: Duration::from_secs(1),
            max_lifetime: Duration::from_secs(5),
        };
        let api = api_with(fixed_clock, policy, Limits::default());
        let server = TestServer::start(api);
        let mut watcher = Client::connect(&server).await;
        let started = Instant::now();
        let response = watcher
            .request("GET", "/apis/muak.dev/v1/tests?watch=1&from=0", None)
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let mut lines = LineStream::new(response.into_body());
        let initial = lines.next_line(Duration::from_secs(2)).await.unwrap();

        // ACT
        let overflow = batch("x", 1030);
        assert_eq!(
            server
                .api()
                .apply(&overflow)
                .unwrap()
                .get("resource_version"),
            Some(&json!(1030_u64))
        );
        let rest = read_rest(&mut lines, Duration::from_secs(2)).await;
        let elapsed = started.elapsed();

        // ASSERT
        assert_eq!(
            serde_json::from_str::<Value>(&initial).unwrap(),
            json!({ "type": "bookmark", "resource_version": 0_u64 })
        );
        let parsed = values(&rest);
        assert_eq!(parsed, vec![json!({ "type": "resync" })]);
        assert!(elapsed < Duration::from_secs(2));
    }
}
