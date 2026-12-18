#[cfg(test)]
mod tests {
    use reconcile_runtime::feed::{Config, Event, spawn};
    use reconcile_runtime::wire::identity::ResourceKey;
    use serde_json::{Value, json};

    use crate::common::{
        FakeResource, FakeTimer, Script, TEST_TIMEOUT, TestServer, WatchPlan, drain_sleeps,
        gadget_kind, wait_for_watch_closed, widget_kind,
    };

    fn config() -> Config {
        Config {
            base_delay_ms: 100,
            max_delay_ms: 250,
        }
    }

    fn resource_event(event_type: &str, name: &str, resource_version: u64) -> Value {
        let mut resource = FakeResource::widget(name);
        resource.resource_version = resource_version;
        json!({"type": event_type, "resource": resource.build()})
    }

    fn bookmark(resource_version: u64) -> Value {
        json!({"type": "bookmark", "resource_version": resource_version})
    }

    fn resource_value(name: &str, resource_version: u64) -> Value {
        let mut resource = FakeResource::widget(name);
        resource.resource_version = resource_version;
        resource.build()
    }

    #[tokio::test]
    async fn watcher_replays_initial_stream_and_live_events_into_cache() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            watcher_replays_initial_stream_and_live_events_into_cache_body(),
        )
        .await
        .unwrap();
    }

    async fn watcher_replays_initial_stream_and_live_events_into_cache_body() {
        // ARRANGE
        let server = TestServer::start();
        server.enqueue_watch(WatchPlan::Open).await;
        let (timer, _sleeps) = FakeTimer::new();
        let mut watcher = spawn(server.path(), vec![widget_kind()], &config(), &timer);
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();

        // ACT
        server
            .send_watch(&target, &resource_event("added", "a", 2))
            .await;
        server.send_watch(&target, &bookmark(2)).await;
        server
            .send_watch(&target, &resource_event("modified", "a", 3))
            .await;
        server
            .send_watch(&target, &resource_event("deleted", "a", 3))
            .await;
        server
            .send_watch(&target, &resource_event("added", "b", 4))
            .await;
        server.send_watch(&target, &bookmark(9)).await;
        let added = watcher.next_event().await.unwrap();
        let initial_bookmark = watcher.next_event().await.unwrap();
        let modified = watcher.next_event().await.unwrap();
        let deleted = watcher.next_event().await.unwrap();
        let second_added = watcher.next_event().await.unwrap();
        let final_bookmark = watcher.next_event().await.unwrap();

        // ASSERT
        assert_eq!(target, "/apis/example.test/v1/widgets?watch=1&from=0");
        assert!(matches!(
            &added,
            Event::Added { key, resource }
                if key.name == "a" && resource.resource_version() == 2
        ));
        assert!(matches!(
            initial_bookmark,
            Event::Bookmark {
                resource_version: 2
            }
        ));
        assert!(matches!(
            &modified,
            Event::Modified { resource, .. } if resource.resource_version() == 3
        ));
        assert!(matches!(&deleted, Event::Deleted { key, .. } if key.name == "a"));
        assert!(matches!(
            &second_added,
            Event::Added { key, .. } if key.name == "b"
        ));
        assert!(matches!(
            final_bookmark,
            Event::Bookmark {
                resource_version: 9
            }
        ));
        assert_eq!(watcher.cache().resource_version(), Some(9));
        assert_eq!(watcher.cache().len(), 1);
        let cached_key = ResourceKey {
            api_version: "example.test/v1".to_owned(),
            kind: "Widget".to_owned(),
            name: "b".to_owned(),
        };
        assert_eq!(
            watcher.cache().get(&cached_key).unwrap().resource_version(),
            4
        );
    }

    #[tokio::test]
    async fn watcher_resync_lists_all_pages_and_reopens_from_snapshot_version() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            watcher_resync_lists_all_pages_and_reopens_from_snapshot_version_body(),
        )
        .await
        .unwrap();
    }

    async fn watcher_resync_lists_all_pages_and_reopens_from_snapshot_version_body() {
        // ARRANGE
        let server = TestServer::start();
        let (timer, mut sleeps) = FakeTimer::new();
        let mut watcher = spawn(server.path(), vec![widget_kind()], &config(), &timer);
        let first_targets = server.await_watches(1).await;
        let first_target = first_targets[0].clone();
        server
            .send_watch(&first_target, &resource_event("added", "a", 2))
            .await;
        server
            .send_watch(&first_target, &resource_event("added", "b", 2))
            .await;
        server.send_watch(&first_target, &bookmark(2)).await;
        for _ in 0..3_u8 {
            let _event = watcher.next_event().await.unwrap();
        }
        let first_page = json!({
            "items": [{
                "api_version": "example.test/v1",
                "kind": "Widget",
                "name": "a",
                "uid": 1_u64,
                "generation": 1_u64,
                "resource_version": 5_u64,
                "observed_generation": 0_u64,
                "finalizers": [],
                "spec": {}
            }],
            "resource_version": 6_u64,
            "continue": "a"
        });
        let second_page = json!({
            "items": [FakeResource::widget("c").build()],
            "resource_version": 6_u64
        });
        server.enqueue_list(Script::ok(first_page)).await;
        server.enqueue_list(Script::ok(second_page)).await;

        // ACT
        server
            .send_watch(&first_target, &json!({"type": "resync"}))
            .await;
        let deleted = watcher.next_event().await.unwrap();
        let modified = watcher.next_event().await.unwrap();
        let added = watcher.next_event().await.unwrap();
        let snapshot_bookmark = watcher.next_event().await.unwrap();
        let targets = server.await_watches(2).await;

        // ASSERT
        assert!(matches!(&deleted, Event::Deleted { key, .. } if key.name == "b"));
        assert!(matches!(
            &modified,
            Event::Modified { key, resource }
                if key.name == "a" && resource.resource_version() == 5
        ));
        assert!(matches!(&added, Event::Added { key, .. } if key.name == "c"));
        assert!(matches!(
            snapshot_bookmark,
            Event::Bookmark {
                resource_version: 6
            }
        ));
        assert_eq!(targets[1], "/apis/example.test/v1/widgets?watch=1&from=6");
        let requests = server.requests().await;
        assert_eq!(
            requests[1].target,
            "/apis/example.test/v1/widgets?limit=100"
        );
        assert_eq!(
            requests[2].target,
            "/apis/example.test/v1/widgets?limit=100&continue=a"
        );
        assert_eq!(drain_sleeps(&mut sleeps), vec![100]);
    }

    #[tokio::test]
    async fn watcher_resync_replays_events_after_earliest_page_version() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            watcher_resync_replays_events_after_earliest_page_version_body(),
        )
        .await
        .unwrap();
    }

    async fn watcher_resync_replays_events_after_earliest_page_version_body() {
        // ARRANGE
        let server = TestServer::start();
        let (timer, _sleeps) = FakeTimer::new();
        let mut watcher = spawn(server.path(), vec![widget_kind()], &config(), &timer);
        let first_targets = server.await_watches(1).await;
        let first_target = first_targets[0].clone();
        server
            .send_watch(&first_target, &resource_event("added", "a", 2))
            .await;
        server
            .send_watch(&first_target, &resource_event("added", "b", 2))
            .await;
        server.send_watch(&first_target, &bookmark(2)).await;
        for _ in 0..3_u8 {
            let _event = watcher.next_event().await.unwrap();
        }
        let first_page = json!({
            "items": [resource_value("a", 5)],
            "resource_version": 6_u64,
            "continue": "a"
        });
        let second_page = json!({
            "items": [resource_value("c", 8)],
            "resource_version": 8_u64
        });
        server.enqueue_list(Script::ok(first_page)).await;
        server.enqueue_list(Script::ok(second_page)).await;

        // ACT
        server
            .send_watch(&first_target, &json!({"type": "resync"}))
            .await;
        let deleted = watcher.next_event().await.unwrap();
        let modified = watcher.next_event().await.unwrap();
        let added = watcher.next_event().await.unwrap();
        let snapshot_bookmark = watcher.next_event().await.unwrap();
        let targets = server.await_watches(2).await;
        let second_target = targets[1].clone();
        server
            .send_watch_batch(
                &second_target,
                &[
                    resource_event("modified", "a", 7),
                    resource_event("deleted", "c", 9),
                ],
            )
            .await;
        let caught_up = watcher.next_event().await.unwrap();
        let deleted_late = watcher.next_event().await.unwrap();

        // ASSERT
        assert!(matches!(&deleted, Event::Deleted { key, .. } if key.name == "b"));
        assert!(matches!(
            &modified,
            Event::Modified { key, resource }
                if key.name == "a" && resource.resource_version() == 5
        ));
        assert!(matches!(&added, Event::Added { key, .. } if key.name == "c"));
        assert!(matches!(
            snapshot_bookmark,
            Event::Bookmark {
                resource_version: 6
            }
        ));
        assert_eq!(
            second_target,
            "/apis/example.test/v1/widgets?watch=1&from=6"
        );
        assert!(matches!(
            &caught_up,
            Event::Modified { key, resource }
                if key.name == "a" && resource.resource_version() == 7
        ));
        assert!(matches!(&deleted_late, Event::Deleted { key, .. } if key.name == "c"));
        let key_a = ResourceKey {
            api_version: "example.test/v1".to_owned(),
            kind: "Widget".to_owned(),
            name: "a".to_owned(),
        };
        assert_eq!(watcher.cache().get(&key_a).unwrap().resource_version(), 7);
        assert_eq!(watcher.cache().len(), 1);
    }

    #[tokio::test]
    async fn watcher_reopens_after_gone_on_relisted_watch() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            watcher_reopens_after_gone_on_relisted_watch_body(),
        )
        .await
        .unwrap();
    }

    async fn watcher_reopens_after_gone_on_relisted_watch_body() {
        // ARRANGE
        let server = TestServer::start();
        server.enqueue_watch(WatchPlan::Open).await;
        server
            .enqueue_list(Script::ok(json!({
                "items": [resource_value("a", 4)],
                "resource_version": 4_u64
            })))
            .await;
        server
            .enqueue_watch(WatchPlan::Response(Script::status(
                410,
                json!({"reason": "Gone", "message": "watch cursor expired"}),
            )))
            .await;
        server
            .enqueue_list(Script::ok(json!({
                "items": [resource_value("a", 5)],
                "resource_version": 5_u64
            })))
            .await;
        let (timer, mut sleeps) = FakeTimer::new();
        let mut watcher = spawn(server.path(), vec![widget_kind()], &config(), &timer);
        let first_targets = server.await_watches(1).await;
        let first_target = first_targets[0].clone();
        server
            .send_watch(&first_target, &resource_event("added", "a", 2))
            .await;
        server.send_watch(&first_target, &bookmark(2)).await;
        for _ in 0..2_u8 {
            let _event = watcher.next_event().await.unwrap();
        }

        // ACT
        server.close_watch(&first_target).await;
        let first_relist = watcher.next_event().await.unwrap();
        let bookmark_after_gone = watcher.next_event().await.unwrap();
        let second_relist = watcher.next_event().await.unwrap();
        let final_bookmark = watcher.next_event().await.unwrap();
        let targets = server.await_watches(2).await;

        // ASSERT
        assert!(matches!(
            &first_relist,
            Event::Modified { key, resource }
                if key.name == "a" && resource.resource_version() == 4
        ));
        assert!(matches!(
            bookmark_after_gone,
            Event::Bookmark {
                resource_version: 4
            }
        ));
        assert!(matches!(
            &second_relist,
            Event::Modified { key, resource }
                if key.name == "a" && resource.resource_version() == 5
        ));
        assert!(matches!(
            final_bookmark,
            Event::Bookmark {
                resource_version: 5
            }
        ));
        assert_eq!(targets[1], "/apis/example.test/v1/widgets?watch=1&from=5");
        let requests = server.requests().await;
        assert_eq!(requests.len(), 5);
        assert_eq!(
            requests[2].target,
            "/apis/example.test/v1/widgets?watch=1&from=4"
        );
        assert_eq!(
            requests[4].target,
            "/apis/example.test/v1/widgets?watch=1&from=5"
        );
        assert_eq!(drain_sleeps(&mut sleeps), vec![100, 200]);
    }

    #[tokio::test]
    async fn watcher_reconnects_after_eof_with_relist() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            watcher_reconnects_after_eof_with_relist_body(),
        )
        .await
        .unwrap();
    }

    async fn watcher_reconnects_after_eof_with_relist_body() {
        // ARRANGE
        let server = TestServer::start();
        let (timer, mut sleeps) = FakeTimer::new();
        let mut watcher = spawn(server.path(), vec![widget_kind()], &config(), &timer);
        let first_targets = server.await_watches(1).await;
        let first_target = first_targets[0].clone();
        server
            .enqueue_list(Script::ok(json!({
                "items": [],
                "resource_version": 7_u64
            })))
            .await;

        // ACT
        server.close_watch(&first_target).await;
        let second_targets = server.await_watches(2).await;
        let bookmark_event = watcher.next_event().await.unwrap();

        // ASSERT
        assert_eq!(
            second_targets[1],
            "/apis/example.test/v1/widgets?watch=1&from=7"
        );
        assert!(matches!(
            bookmark_event,
            Event::Bookmark {
                resource_version: 7
            }
        ));
        assert_eq!(drain_sleeps(&mut sleeps), vec![100]);
    }

    #[tokio::test]
    async fn watcher_reconnects_after_transport_error() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            watcher_reconnects_after_transport_error_body(),
        )
        .await
        .unwrap();
    }

    async fn watcher_reconnects_after_transport_error_body() {
        // ARRANGE
        let server = TestServer::start();
        let (timer, mut sleeps) = FakeTimer::new();
        let watcher = spawn(server.path(), vec![widget_kind()], &config(), &timer);
        let first_targets = server.await_watches(1).await;
        let first_target = first_targets[0].clone();
        server
            .enqueue_list(Script::ok(json!({
                "items": [],
                "resource_version": 4_u64
            })))
            .await;

        // ACT
        server.fail_watch(&first_target).await;
        let targets = server.await_watches(2).await;

        // ASSERT
        assert_eq!(targets[1], "/apis/example.test/v1/widgets?watch=1&from=4");
        let requests = server.requests().await;
        assert_eq!(
            requests[1].target,
            "/apis/example.test/v1/widgets?limit=100"
        );
        assert_eq!(drain_sleeps(&mut sleeps), vec![100]);
        drop(watcher);
    }

    #[tokio::test]
    async fn watcher_handles_gone_watch_and_backs_off_on_list_failures() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            watcher_handles_gone_watch_and_backs_off_on_list_failures_body(),
        )
        .await
        .unwrap();
    }

    async fn watcher_handles_gone_watch_and_backs_off_on_list_failures_body() {
        // ARRANGE
        let server = TestServer::start();
        server
            .enqueue_watch(WatchPlan::Response(Script::status(
                410,
                json!({"reason": "Gone", "message": "watch expired"}),
            )))
            .await;
        server
            .enqueue_list(Script::status(
                503,
                json!({"reason": "Internal", "message": "unavailable"}),
            ))
            .await;
        server
            .enqueue_list(Script::ok(json!({
                "items": [FakeResource::widget("a").build()],
                "resource_version": 4_u64
            })))
            .await;
        let (timer, mut sleeps) = FakeTimer::new();
        let mut watcher = spawn(server.path(), vec![widget_kind()], &config(), &timer);

        // ACT
        let targets = server.await_watches(1).await;
        let added = watcher.next_event().await.unwrap();
        let bookmark_event = watcher.next_event().await.unwrap();
        let requests = server.requests().await;

        // ASSERT
        assert!(matches!(&added, Event::Added { key, .. } if key.name == "a"));
        assert!(matches!(
            bookmark_event,
            Event::Bookmark {
                resource_version: 4
            }
        ));
        assert_eq!(targets[0], "/apis/example.test/v1/widgets?watch=1&from=4");
        assert_eq!(requests.len(), 4);
        assert_eq!(
            requests[0].target,
            "/apis/example.test/v1/widgets?watch=1&from=0"
        );
        assert_eq!(
            requests[1].target,
            "/apis/example.test/v1/widgets?limit=100"
        );
        assert_eq!(
            requests[2].target,
            "/apis/example.test/v1/widgets?limit=100"
        );
        assert_eq!(
            requests[3].target,
            "/apis/example.test/v1/widgets?watch=1&from=4"
        );
        assert_eq!(drain_sleeps(&mut sleeps), vec![100, 200]);
    }

    #[tokio::test]
    async fn watcher_reconnects_on_invalid_ndjson_line() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            watcher_reconnects_on_invalid_ndjson_line_body(),
        )
        .await
        .unwrap();
    }

    async fn watcher_reconnects_on_invalid_ndjson_line_body() {
        // ARRANGE
        let server = TestServer::start();
        let (timer, mut sleeps) = FakeTimer::new();
        let watcher = spawn(server.path(), vec![widget_kind()], &config(), &timer);
        let first_targets = server.await_watches(1).await;
        let first_target = first_targets[0].clone();
        server
            .enqueue_list(Script::ok(json!({
                "items": [],
                "resource_version": 3_u64
            })))
            .await;

        // ACT
        server.send_watch_raw(&first_target, "{not-json").await;
        let targets = server.await_watches(2).await;

        // ASSERT
        assert_eq!(targets[1], "/apis/example.test/v1/widgets?watch=1&from=3");
        assert_eq!(drain_sleeps(&mut sleeps), vec![100]);
        drop(watcher);
    }

    #[tokio::test]
    async fn dropping_watcher_closes_watch_stream() {
        tokio::time::timeout(TEST_TIMEOUT, dropping_watcher_closes_watch_stream_body())
            .await
            .unwrap();
    }

    async fn dropping_watcher_closes_watch_stream_body() {
        // ARRANGE
        let server = TestServer::start();
        let (timer, _sleeps) = FakeTimer::new();
        let watcher = spawn(server.path(), vec![widget_kind()], &config(), &timer);
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();

        // ACT
        drop(watcher);
        wait_for_watch_closed(&server, &target).await;

        // ASSERT
        assert!(server.watch_closed(&target).await);
    }

    #[tokio::test]
    async fn watcher_spawns_independent_streams_for_multiple_kinds() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            watcher_spawns_independent_streams_for_multiple_kinds_body(),
        )
        .await
        .unwrap();
    }

    async fn watcher_spawns_independent_streams_for_multiple_kinds_body() {
        // ARRANGE
        let server = TestServer::start();
        let (timer, _sleeps) = FakeTimer::new();

        // ACT
        let mut watcher = spawn(
            server.path(),
            vec![widget_kind(), gadget_kind()],
            &config(),
            &timer,
        );
        let targets = server.await_watches(2).await;

        // ASSERT
        assert!(
            targets
                .iter()
                .any(|target| target == "/apis/example.test/v1/widgets?watch=1&from=0")
        );
        assert!(
            targets
                .iter()
                .any(|target| target == "/apis/example.test/v1/gadgets?watch=1&from=0")
        );
        assert!(watcher.try_next_event().is_none());
    }
}
