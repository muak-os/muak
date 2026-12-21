#[cfg(test)]
mod tests {
    use core::time::Duration;

    use reconcile_api::types::{Limits, WatchPolicy};
    use reconcile_client_unix::raw::LineStream;
    use serde_json::{Value, json};

    use crate::common::{
        LINK_API, PLAIN_API, TestServer, api, api_with, apply, delete, link_document,
        plain_document, put, status_body, timed,
    };

    async fn next_event(lines: &mut LineStream) -> Value {
        let line = lines.next_line().await.unwrap().unwrap();

        serde_json::from_str(&line).unwrap()
    }

    #[tokio::test]
    async fn watch_streams_replay_bookmark_and_live_events_in_order() {
        timed(watch_live_events_body()).await;
    }

    async fn watch_live_events_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let applied = apply(
            &mut client,
            &[
                link_document("alpha", json!({})),
                link_document("beta", json!({})),
            ],
        )
        .await;
        assert_eq!(applied.status, 200);
        let path = format!("/apis/{LINK_API}/links?watch=1");
        let response = client.stream(&path).await.unwrap();
        let status = response.status;
        let content_type = response.content_type;
        let mut lines = response.lines;

        // ACT
        let first = next_event(&mut lines).await;
        let second = next_event(&mut lines).await;
        let bookmark = next_event(&mut lines).await;
        let added = apply(&mut client, &[link_document("gamma", json!({}))]).await;
        let added_event = next_event(&mut lines).await;
        let modified = put(
            &mut client,
            &format!("/apis/{LINK_API}/links/alpha/status"),
            &status_body(1, &json!({"ready": true})),
        )
        .await;
        let modified_event = next_event(&mut lines).await;
        let deleted = delete(&mut client, &format!("/apis/{LINK_API}/links/gamma")).await;
        let deleted_event = next_event(&mut lines).await;
        let other_kind = apply(&mut client, &[plain_document("plain0")]).await;
        let after_other = apply(&mut client, &[link_document("delta", json!({}))]).await;
        let delta_event = next_event(&mut lines).await;

        // ASSERT
        assert_eq!(status, 200);
        assert_eq!(content_type.as_deref(), Some("application/x-ndjson"));
        assert_eq!(first["type"], json!("added"));
        assert_eq!(first["resource"]["name"], json!("alpha"));
        assert_eq!(first["resource"]["resource_version"], json!(1_u64));
        assert_eq!(second["type"], json!("added"));
        assert_eq!(second["resource"]["name"], json!("beta"));
        assert_eq!(second["resource"]["resource_version"], json!(2_u64));
        assert_eq!(
            bookmark,
            json!({"type": "bookmark", "resource_version": 2_u64})
        );
        assert_eq!(added.status, 200);
        assert_eq!(added_event["type"], json!("added"));
        assert_eq!(added_event["resource"]["name"], json!("gamma"));
        assert_eq!(added_event["resource"]["resource_version"], json!(3_u64));
        assert_eq!(modified.status, 200);
        assert_eq!(modified_event["type"], json!("modified"));
        assert_eq!(modified_event["resource"]["name"], json!("alpha"));
        assert_eq!(modified_event["resource"]["status"], json!({"ready": true}));
        assert_eq!(modified_event["resource"]["resource_version"], json!(4_u64));
        assert_eq!(deleted.status, 200);
        assert_eq!(deleted_event["type"], json!("deleted"));
        assert_eq!(deleted_event["resource"]["name"], json!("gamma"));
        assert_eq!(deleted_event["resource"]["resource_version"], json!(5_u64));
        assert_eq!(other_kind.status, 200);
        assert_eq!(after_other.status, 200);
        assert_eq!(delta_event["type"], json!("added"));
        assert_eq!(delta_event["resource"]["name"], json!("delta"));
        assert_eq!(delta_event["resource"]["resource_version"], json!(7_u64));
    }

    #[tokio::test]
    async fn watch_from_version_replays_newer_events_and_current_bookmark() {
        timed(watch_from_version_body()).await;
    }

    async fn watch_from_version_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let applied = apply(
            &mut client,
            &[
                link_document("alpha", json!({})),
                link_document("beta", json!({})),
                link_document("gamma", json!({})),
            ],
        )
        .await;
        assert_eq!(applied.status, 200);
        let path = format!("/apis/{LINK_API}/links?watch=1&from=1");
        let response = client.stream(&path).await.unwrap();
        let mut lines = response.lines;

        // ACT
        let first = next_event(&mut lines).await;
        let second = next_event(&mut lines).await;
        let bookmark = next_event(&mut lines).await;
        let mut current_client = server.client().await;
        let current_path = format!("/apis/{LINK_API}/links?watch=1&from=3");
        let current = current_client.stream(&current_path).await.unwrap();
        let mut current_lines = current.lines;
        let current_bookmark = next_event(&mut current_lines).await;

        // ASSERT
        assert_eq!(first["type"], json!("added"));
        assert_eq!(first["resource"]["name"], json!("beta"));
        assert_eq!(first["resource"]["resource_version"], json!(2_u64));
        assert_eq!(second["type"], json!("added"));
        assert_eq!(second["resource"]["name"], json!("gamma"));
        assert_eq!(second["resource"]["resource_version"], json!(3_u64));
        assert_eq!(
            bookmark,
            json!({"type": "bookmark", "resource_version": 3_u64})
        );
        assert_eq!(
            current_bookmark,
            json!({"type": "bookmark", "resource_version": 3_u64})
        );
    }

    #[tokio::test]
    async fn watch_errors_return_json_envelopes_without_streaming() {
        timed(watch_errors_body()).await;
    }

    async fn watch_errors_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let documents = (0_usize..1030_usize)
            .map(|index| plain_document(&format!("p{index:04}")))
            .collect::<Vec<_>>();
        let applied = apply(&mut client, &documents).await;
        assert_eq!(applied.status, 200);

        // ACT
        let stale_path = format!("/apis/{PLAIN_API}/plains?watch=1&from=1");
        let stale = client.stream(&stale_path).await.unwrap();
        let future_path = format!("/apis/{PLAIN_API}/plains?watch=1&from=1031");
        let future = client.stream(&future_path).await.unwrap();
        let unknown_path = format!("/apis/{LINK_API}/ghosts?watch=1");
        let unknown = client.stream(&unknown_path).await.unwrap();
        let stale_status = stale.status;
        let stale_type = stale.content_type;
        let mut stale_lines = stale.lines;
        let stale_event = next_event(&mut stale_lines).await;
        let stale_end = stale_lines.next_line().await.unwrap();
        let future_status = future.status;
        let mut future_lines = future.lines;
        let future_event = next_event(&mut future_lines).await;
        let future_end = future_lines.next_line().await.unwrap();
        let unknown_status = unknown.status;
        let mut unknown_lines = unknown.lines;
        let unknown_event = next_event(&mut unknown_lines).await;
        let unknown_end = unknown_lines.next_line().await.unwrap();

        // ASSERT
        assert_eq!(stale_status, 410);
        assert_eq!(stale_type.as_deref(), Some("application/json"));
        assert_eq!(
            stale_event,
            json!({
                "reason": "Gone",
                "message": "watch history is no longer available"
            })
        );
        assert_eq!(stale_end, None);
        assert_eq!(future_status, 410);
        assert_eq!(future_event["reason"], json!("Gone"));
        assert_eq!(future_end, None);
        assert_eq!(unknown_status, 404);
        assert_eq!(
            unknown_event,
            json!({"reason": "NotFound", "message": "resource not found"})
        );
        assert_eq!(unknown_end, None);
    }

    #[tokio::test]
    async fn watch_heartbeat_emits_bookmark_when_idle() {
        timed(watch_heartbeat_body()).await;
    }

    async fn watch_heartbeat_body() {
        // ARRANGE
        let policy = WatchPolicy {
            heartbeat: Duration::from_millis(40),
            max_lifetime: Duration::from_secs(10),
        };
        let server = TestServer::start(api_with(policy, Limits::default()));
        let mut client = server.client().await;
        let applied = apply(&mut client, &[link_document("alpha", json!({}))]).await;
        assert_eq!(applied.status, 200);
        let path = format!("/apis/{LINK_API}/links?watch=1&from=1");
        let response = client.stream(&path).await.unwrap();
        let mut lines = response.lines;

        // ACT
        let initial = next_event(&mut lines).await;
        let heartbeat = next_event(&mut lines).await;

        // ASSERT
        assert_eq!(
            initial,
            json!({"type": "bookmark", "resource_version": 1_u64})
        );
        assert_eq!(
            heartbeat,
            json!({"type": "bookmark", "resource_version": 1_u64})
        );
    }

    #[tokio::test]
    async fn watch_max_lifetime_emits_final_bookmark_and_closes() {
        timed(watch_lifetime_body()).await;
    }

    async fn watch_lifetime_body() {
        // ARRANGE
        let policy = WatchPolicy {
            heartbeat: Duration::from_secs(30),
            max_lifetime: Duration::from_millis(60),
        };
        let server = TestServer::start(api_with(policy, Limits::default()));
        let mut client = server.client().await;
        let applied = apply(&mut client, &[link_document("alpha", json!({}))]).await;
        assert_eq!(applied.status, 200);
        let path = format!("/apis/{LINK_API}/links?watch=1&from=1");
        let response = client.stream(&path).await.unwrap();
        let mut lines = response.lines;

        // ACT
        let initial = next_event(&mut lines).await;
        let closing = next_event(&mut lines).await;
        let end = lines.next_line().await.unwrap();

        // ASSERT
        assert_eq!(
            initial,
            json!({"type": "bookmark", "resource_version": 1_u64})
        );
        assert_eq!(
            closing,
            json!({"type": "bookmark", "resource_version": 1_u64})
        );
        assert_eq!(end, None);
    }

    #[tokio::test]
    async fn watch_max_lifetime_bookmarks_latest_replayed_version() {
        timed(watch_lifetime_latest_body()).await;
    }

    async fn watch_lifetime_latest_body() {
        // ARRANGE
        let policy = WatchPolicy {
            heartbeat: Duration::from_secs(30),
            max_lifetime: Duration::from_millis(60),
        };
        let server = TestServer::start(api_with(policy, Limits::default()));
        let mut client = server.client().await;
        let applied = apply(
            &mut client,
            &[
                link_document("alpha", json!({})),
                link_document("beta", json!({})),
            ],
        )
        .await;
        assert_eq!(applied.status, 200);
        let path = format!("/apis/{LINK_API}/links?watch=1&from=1");
        let response = client.stream(&path).await.unwrap();
        let mut lines = response.lines;

        // ACT
        let replayed = next_event(&mut lines).await;
        let current = next_event(&mut lines).await;
        let closing = next_event(&mut lines).await;
        let end = lines.next_line().await.unwrap();

        // ASSERT
        assert_eq!(replayed["type"], json!("added"));
        assert_eq!(replayed["resource"]["name"], json!("beta"));
        assert_eq!(replayed["resource"]["resource_version"], json!(2_u64));
        assert_eq!(
            current,
            json!({"type": "bookmark", "resource_version": 2_u64})
        );
        assert_eq!(
            closing,
            json!({"type": "bookmark", "resource_version": 2_u64})
        );
        assert_eq!(end, None);
    }

    #[tokio::test]
    async fn watch_resync_is_terminal_without_trailing_bookmark() {
        timed(watch_resync_body()).await;
    }

    async fn watch_resync_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let seed = apply(&mut client, &[plain_document("seed")]).await;
        assert_eq!(seed.status, 200);
        let path = format!("/apis/{PLAIN_API}/plains?watch=1&from=1");
        let response = client.stream(&path).await.unwrap();
        let mut lines = response.lines;
        let initial = next_event(&mut lines).await;
        let documents = (0_usize..70_usize)
            .map(|index| plain_document(&format!("p{index:04}")))
            .collect::<Vec<_>>();

        // ACT
        let applied = apply(&mut client, &documents).await;
        let resync = next_event(&mut lines).await;
        let end = lines.next_line().await.unwrap();

        // ASSERT
        assert_eq!(
            initial,
            json!({"type": "bookmark", "resource_version": 1_u64})
        );
        assert_eq!(applied.status, 200);
        assert_eq!(resync, json!({"type": "resync"}));
        assert_eq!(end, None);
    }

    #[tokio::test]
    async fn dropping_client_during_watch_allows_reopen_without_hang() {
        timed(dropping_client_body()).await;
    }

    async fn dropping_client_body() {
        // ARRANGE
        let policy = WatchPolicy {
            heartbeat: Duration::from_millis(20),
            max_lifetime: Duration::from_secs(10),
        };
        let server = TestServer::start(api_with(policy, Limits::default()));
        let mut watcher = server.client().await;
        let applied = apply(&mut watcher, &[link_document("alpha", json!({}))]).await;
        assert_eq!(applied.status, 200);
        let path = format!("/apis/{LINK_API}/links?watch=1&from=1");
        let response = watcher.stream(&path).await.unwrap();
        let mut watcher_lines = response.lines;
        let initial = next_event(&mut watcher_lines).await;

        // ACT
        drop(watcher_lines);
        drop(watcher);
        tokio::time::sleep(Duration::from_millis(50)).await;
        let mut client = server.client().await;
        let added = apply(&mut client, &[link_document("beta", json!({}))]).await;
        let reopened = client.stream(&path).await.unwrap();
        let reopened_status = reopened.status;
        let mut reopened_lines = reopened.lines;
        let first = next_event(&mut reopened_lines).await;

        // ASSERT
        assert_eq!(
            initial,
            json!({"type": "bookmark", "resource_version": 1_u64})
        );
        assert_eq!(added.status, 200);
        assert!(server.alive());
        assert_eq!(reopened_status, 200);
        assert_eq!(first["type"], json!("added"));
        assert_eq!(first["resource"]["name"], json!("beta"));
        assert_eq!(first["resource"]["resource_version"], json!(2_u64));
    }

    #[tokio::test]
    async fn dropping_watch_stream_keeps_server_responsive() {
        timed(dropping_watch_body()).await;
    }

    async fn dropping_watch_body() {
        // ARRANGE
        let policy = WatchPolicy {
            heartbeat: Duration::from_millis(20),
            max_lifetime: Duration::from_secs(10),
        };
        let server = TestServer::start(api_with(policy, Limits::default()));
        let mut client = server.client().await;
        let applied = apply(&mut client, &[link_document("alpha", json!({}))]).await;
        assert_eq!(applied.status, 200);
        let path = format!("/apis/{LINK_API}/links?watch=1&from=1");
        let response = client.stream(&path).await.unwrap();
        let mut lines = response.lines;
        let initial = next_event(&mut lines).await;

        // ACT
        drop(lines);
        tokio::time::sleep(Duration::from_millis(50)).await;
        let added = apply(&mut client, &[link_document("beta", json!({}))]).await;
        let reopened = client.stream(&path).await.unwrap();
        let reopened_status = reopened.status;
        let mut reopened_lines = reopened.lines;
        let first = next_event(&mut reopened_lines).await;

        // ASSERT
        assert_eq!(
            initial,
            json!({"type": "bookmark", "resource_version": 1_u64})
        );
        assert_eq!(added.status, 200);
        assert!(server.alive());
        assert_eq!(reopened_status, 200);
        assert_eq!(first["type"], json!("added"));
        assert_eq!(first["resource"]["resource_version"], json!(2_u64));
    }
}
