#[cfg(test)]
mod tests {
    use alloc::collections::VecDeque;
    use core::future::Future;

    use reconcile_runtime::Config;
    use reconcile_runtime::executor::{Handler, StatusUpdate};
    use reconcile_runtime::failure::{ApiCallError, RuntimeError};
    use reconcile_runtime::feed::Config as WatchConfig;
    use reconcile_runtime::wire::object::Resource;
    use serde_json::{Map, Value, json};
    use tokio::sync::mpsc;

    use crate::common::{
        FakeResource, FakeTimer, Script, TEST_TIMEOUT, TestServer, drain_sleeps, gadget_kind,
        wait_for_requests, widget_kind,
    };

    enum ConvergeAction {
        Skip,
        Fail,
        NotFound,
        SetFields {
            fields: Value,
            remove: Vec<&'static str>,
        },
    }

    struct Call {
        kind: String,
        name: String,
        resource_version: u64,
        deleting: bool,
        status_before: Option<Value>,
    }

    struct ScriptedHandler {
        actions: VecDeque<ConvergeAction>,
        calls: mpsc::UnboundedSender<Call>,
    }

    impl ScriptedHandler {
        fn new(actions: Vec<ConvergeAction>) -> (Self, mpsc::UnboundedReceiver<Call>) {
            let (calls, receiver) = mpsc::unbounded_channel();

            (
                Self {
                    actions: actions.into(),
                    calls,
                },
                receiver,
            )
        }
    }

    impl Handler for ScriptedHandler {
        fn converge(
            &mut self,
            resource: &Resource,
        ) -> impl Future<Output = Result<Option<StatusUpdate>, RuntimeError>> + Send {
            let call = Call {
                kind: resource.kind().to_owned(),
                name: resource.name().to_owned(),
                resource_version: resource.resource_version(),
                deleting: resource.is_deleting(),
                status_before: resource.status().cloned(),
            };
            let _result = self.calls.send(call);
            let action = self.actions.pop_front().unwrap_or(ConvergeAction::Skip);
            core::future::ready(converge_outcome(action, resource))
        }
    }

    fn converge_outcome(
        action: ConvergeAction,
        resource: &Resource,
    ) -> Result<Option<StatusUpdate>, RuntimeError> {
        match action {
            ConvergeAction::Skip => Ok(None),
            ConvergeAction::Fail => Err(RuntimeError::Other(String::from("converge failure"))),
            ConvergeAction::NotFound => Err(RuntimeError::Api(ApiCallError {
                status: 404,
                reason: Some(String::from("NotFound")),
                message: Some(String::from("resource not found")),
                details: None,
            })),
            ConvergeAction::SetFields { fields, remove } => {
                Ok(Some(observe(resource, &fields, &remove)))
            }
        }
    }

    fn observe(resource: &Resource, fields: &Value, remove: &[&str]) -> StatusUpdate {
        let mut status = resource
            .status()
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for key in remove {
            status.remove(*key);
        }
        merge_fields(&mut status, fields);

        StatusUpdate {
            observed_generation: resource.generation(),
            status: Value::Object(status),
        }
    }

    fn merge_fields(status: &mut Map<String, Value>, fields: &Value) {
        let Some(updates) = fields.as_object() else {
            return;
        };
        for (key, value) in updates {
            status.insert(key.clone(), value.clone());
        }
    }

    fn config() -> Config {
        Config {
            queue_capacity: 8,
            base_delay_ms: 100,
            max_delay_ms: 250,
            max_attempts: None,
            conflict_rate_per_sec: 10,
            conflict_burst: 10,
            watch: WatchConfig {
                base_delay_ms: 100,
                max_delay_ms: 5000,
            },
        }
    }

    fn request_json(body: &[u8]) -> Value {
        serde_json::from_slice(body).unwrap()
    }

    fn event(event_type: &str, resource: Value) -> Value {
        let mut object = Map::new();
        object.insert(String::from("type"), Value::from(event_type));
        object.insert(String::from("resource"), resource);
        Value::Object(object)
    }

    #[tokio::test]
    async fn executor_writes_merged_status_with_precondition_and_observed_generation() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            executor_writes_merged_status_with_precondition_and_observed_generation_body(),
        )
        .await
        .unwrap();
    }

    async fn executor_writes_merged_status_with_precondition_and_observed_generation_body() {
        // ARRANGE
        let server = TestServer::start();
        let (handler, mut calls) = ScriptedHandler::new(vec![ConvergeAction::SetFields {
            fields: json!({"exists": true, "mtu": 1500_u64}),
            remove: Vec::new(),
        }]);
        let (timer, _sleeps) = FakeTimer::new();
        let _handle = reconcile_runtime::executor::spawn(
            server.path(),
            vec![widget_kind()],
            config(),
            timer,
            handler,
        );
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();
        let mut resource = FakeResource::widget("one");
        resource.resource_version = 4;
        resource.generation = 2;
        resource.observed_generation = 1;
        resource.status = json!({"ready": true, "conditions": [{"type": "Ready"}]});
        server
            .enqueue_status(Script::ok(json!({"resource_version": 5_u64})))
            .await;

        // ACT
        server
            .send_watch(&target, &event("added", resource.build()))
            .await;
        let call = calls.recv().await.unwrap();
        let requests = wait_for_requests(&server, 2).await;

        // ASSERT
        assert_eq!(call.name, "one");
        assert_eq!(call.resource_version, 4);
        assert!(!call.deleting);
        assert_eq!(requests[1].method, "PUT");
        assert_eq!(
            requests[1].target,
            "/apis/example.test/v1/widgets/one/status?uid=1&resource_version=4"
        );
        assert_eq!(
            request_json(&requests[1].body),
            json!({
                "observed_generation": 2_u64,
                "status": {
                    "ready": true,
                    "conditions": [{"type": "Ready"}],
                    "exists": true,
                    "mtu": 1500_u64
                }
            })
        );
    }

    #[tokio::test]
    async fn executor_conflict_rereads_and_retries_callback_with_fresh_status() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            executor_conflict_rereads_and_retries_callback_with_fresh_status_body(),
        )
        .await
        .unwrap();
    }

    async fn executor_conflict_rereads_and_retries_callback_with_fresh_status_body() {
        // ARRANGE
        let server = TestServer::start();
        let (handler, mut calls) = ScriptedHandler::new(vec![
            ConvergeAction::SetFields {
                fields: json!({"exists": true}),
                remove: Vec::new(),
            },
            ConvergeAction::SetFields {
                fields: json!({"exists": true}),
                remove: Vec::new(),
            },
        ]);
        let (timer, mut sleeps) = FakeTimer::new();
        let _handle = reconcile_runtime::executor::spawn(
            server.path(),
            vec![widget_kind()],
            config(),
            timer,
            handler,
        );
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();
        let mut initial = FakeResource::widget("one");
        initial.resource_version = 1;
        initial.generation = 2;
        initial.status = json!({"ready": false, "mtu": 1500_u64});
        server
            .enqueue_status(Script::status(
                409,
                json!({
                    "reason": "Conflict",
                    "message": "stale version",
                    "details": {"uid": 1_u64, "resource_version": 2_u64}
                }),
            ))
            .await;
        let mut latest = FakeResource::widget("one");
        latest.resource_version = 2;
        latest.generation = 2;
        latest.observed_generation = 1;
        latest.status = json!({"ready": true, "mtu": 1500_u64});
        server.enqueue_get(Script::ok(latest.build())).await;
        server
            .enqueue_status(Script::ok(json!({"resource_version": 3_u64})))
            .await;

        // ACT
        server
            .send_watch(&target, &event("added", initial.build()))
            .await;
        let first_call = calls.recv().await.unwrap();
        let second_call = calls.recv().await.unwrap();
        let requests = wait_for_requests(&server, 4).await;

        // ASSERT
        assert_eq!(first_call.resource_version, 1);
        assert_eq!(second_call.resource_version, 2);
        assert_eq!(
            second_call.status_before,
            Some(json!({"ready": true, "mtu": 1500_u64}))
        );
        assert_eq!(drain_sleeps(&mut sleeps), Vec::<u64>::new());
        assert_eq!(requests.len(), 4);
        assert_eq!(
            requests[1].target,
            "/apis/example.test/v1/widgets/one/status?uid=1&resource_version=1"
        );
        assert_eq!(requests[2].method, "GET");
        assert_eq!(requests[3].method, "PUT");
        assert_eq!(
            requests[3].target,
            "/apis/example.test/v1/widgets/one/status?uid=1&resource_version=2"
        );
        assert_eq!(
            request_json(&requests[3].body),
            json!({
                "observed_generation": 2_u64,
                "status": {"ready": true, "mtu": 1500_u64, "exists": true}
            })
        );
    }

    #[tokio::test]
    async fn executor_drops_resource_when_status_write_returns_not_found() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            executor_drops_resource_when_status_write_returns_not_found_body(),
        )
        .await
        .unwrap();
    }

    async fn executor_drops_resource_when_status_write_returns_not_found_body() {
        // ARRANGE
        let server = TestServer::start();
        let (handler, mut calls) = ScriptedHandler::new(vec![ConvergeAction::SetFields {
            fields: json!({"exists": true}),
            remove: Vec::new(),
        }]);
        let (timer, mut sleeps) = FakeTimer::new();
        let _handle = reconcile_runtime::executor::spawn(
            server.path(),
            vec![widget_kind()],
            config(),
            timer,
            handler,
        );
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();
        server
            .enqueue_status(Script::status(
                404,
                json!({"reason": "NotFound", "message": "resource not found"}),
            ))
            .await;

        // ACT
        server
            .send_watch(
                &target,
                &event("added", FakeResource::widget("one").build()),
            )
            .await;
        let _call = calls.recv().await.unwrap();
        let requests = wait_for_requests(&server, 2).await;
        tokio::task::yield_now().await;

        // ASSERT
        assert_eq!(requests.len(), 2);
        assert!(calls.try_recv().is_err());
        assert_eq!(drain_sleeps(&mut sleeps), Vec::<u64>::new());
    }

    #[tokio::test]
    async fn executor_drops_resource_when_callback_returns_not_found() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            executor_drops_resource_when_callback_returns_not_found_body(),
        )
        .await
        .unwrap();
    }

    async fn executor_drops_resource_when_callback_returns_not_found_body() {
        // ARRANGE
        let server = TestServer::start();
        let (handler, mut calls) = ScriptedHandler::new(vec![ConvergeAction::NotFound]);
        let (timer, mut sleeps) = FakeTimer::new();
        let _handle = reconcile_runtime::executor::spawn(
            server.path(),
            vec![widget_kind()],
            config(),
            timer,
            handler,
        );
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();

        // ACT
        server
            .send_watch(
                &target,
                &event("added", FakeResource::widget("one").build()),
            )
            .await;
        let _call = calls.recv().await.unwrap();
        tokio::task::yield_now().await;

        // ASSERT
        assert_eq!(server.requests().await.len(), 1);
        assert!(calls.try_recv().is_err());
        assert_eq!(drain_sleeps(&mut sleeps), Vec::<u64>::new());
    }

    #[tokio::test]
    async fn executor_retries_callback_errors_with_backoff() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            executor_retries_callback_errors_with_backoff_body(),
        )
        .await
        .unwrap();
    }

    async fn executor_retries_callback_errors_with_backoff_body() {
        // ARRANGE
        let server = TestServer::start();
        let (handler, mut calls) = ScriptedHandler::new(vec![
            ConvergeAction::Fail,
            ConvergeAction::SetFields {
                fields: json!({"exists": true}),
                remove: Vec::new(),
            },
        ]);
        let (timer, mut sleeps) = FakeTimer::new();
        let _handle = reconcile_runtime::executor::spawn(
            server.path(),
            vec![widget_kind()],
            config(),
            timer,
            handler,
        );
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();
        server
            .enqueue_status(Script::ok(json!({"resource_version": 2_u64})))
            .await;

        // ACT
        server
            .send_watch(
                &target,
                &event("added", FakeResource::widget("one").build()),
            )
            .await;
        let _first_call = calls.recv().await.unwrap();
        let _second_call = calls.recv().await.unwrap();
        let requests = wait_for_requests(&server, 2).await;

        // ASSERT
        assert_eq!(requests.len(), 2);
        assert_eq!(drain_sleeps(&mut sleeps), vec![100]);
    }

    #[tokio::test]
    async fn executor_retries_status_write_errors_with_backoff() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            executor_retries_status_write_errors_with_backoff_body(),
        )
        .await
        .unwrap();
    }

    async fn executor_retries_status_write_errors_with_backoff_body() {
        // ARRANGE
        let server = TestServer::start();
        let (handler, mut calls) = ScriptedHandler::new(vec![
            ConvergeAction::SetFields {
                fields: json!({"exists": true}),
                remove: Vec::new(),
            },
            ConvergeAction::SetFields {
                fields: json!({"exists": true}),
                remove: Vec::new(),
            },
        ]);
        let (timer, mut sleeps) = FakeTimer::new();
        let _handle = reconcile_runtime::executor::spawn(
            server.path(),
            vec![widget_kind()],
            config(),
            timer,
            handler,
        );
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();
        server
            .enqueue_status(Script::status(
                500,
                json!({"reason": "Internal", "message": "write failed"}),
            ))
            .await;
        server
            .enqueue_status(Script::ok(json!({"resource_version": 2_u64})))
            .await;

        // ACT
        server
            .send_watch(
                &target,
                &event("added", FakeResource::widget("one").build()),
            )
            .await;
        let _first_call = calls.recv().await.unwrap();
        let _second_call = calls.recv().await.unwrap();
        let requests = wait_for_requests(&server, 3).await;

        // ASSERT
        assert_eq!(requests.len(), 3);
        assert_eq!(drain_sleeps(&mut sleeps), vec![100]);
    }

    #[tokio::test]
    async fn executor_reconciles_deletion_timestamp_and_ignores_deleted_event() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            executor_reconciles_deletion_timestamp_and_ignores_deleted_event_body(),
        )
        .await
        .unwrap();
    }

    async fn executor_reconciles_deletion_timestamp_and_ignores_deleted_event_body() {
        // ARRANGE
        let server = TestServer::start();
        let (handler, mut calls) = ScriptedHandler::new(vec![
            ConvergeAction::SetFields {
                fields: json!({"exists": false, "admin": false}),
                remove: vec!["exists", "admin", "mtu"],
            },
            ConvergeAction::SetFields {
                fields: json!({"exists": true}),
                remove: Vec::new(),
            },
        ]);
        let (timer, _sleeps) = FakeTimer::new();
        let _handle = reconcile_runtime::executor::spawn(
            server.path(),
            vec![widget_kind()],
            config(),
            timer,
            handler,
        );
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();
        let mut deleting_resource = FakeResource::widget("one");
        deleting_resource.resource_version = 5;
        deleting_resource.generation = 3;
        deleting_resource.observed_generation = 2;
        deleting_resource.deletion_timestamp = Some(50);
        deleting_resource.status = json!({
            "ready": true,
            "exists": true,
            "admin": true,
            "mtu": 1500_u64
        });
        let deleting_value = deleting_resource.build();
        server
            .enqueue_status(Script::ok(json!({"resource_version": 6_u64})))
            .await;
        server
            .enqueue_status(Script::ok(json!({"resource_version": 8_u64})))
            .await;

        // ACT
        server
            .send_watch(&target, &event("modified", deleting_value.clone()))
            .await;
        let deletion_call = calls.recv().await.unwrap();
        let _pending = wait_for_requests(&server, 2).await;
        let mut other = FakeResource::widget("two");
        other.resource_version = 7;
        server
            .send_watch_batch(
                &target,
                &[
                    event("deleted", deleting_value),
                    event("added", other.build()),
                ],
            )
            .await;
        let other_call = calls.recv().await.unwrap();
        let requests = wait_for_requests(&server, 3).await;

        // ASSERT
        assert!(deletion_call.deleting);
        assert_eq!(deletion_call.name, "one");
        assert_eq!(deletion_call.resource_version, 5);
        assert_eq!(
            requests[1].target,
            "/apis/example.test/v1/widgets/one/status?uid=1&resource_version=5"
        );
        assert_eq!(
            request_json(&requests[1].body),
            json!({
                "observed_generation": 3_u64,
                "status": {"ready": true, "exists": false, "admin": false}
            })
        );
        assert_eq!(other_call.name, "two");
        assert_eq!(requests.len(), 3);
        assert!(calls.try_recv().is_err());
    }

    #[tokio::test]
    async fn executor_skips_status_write_for_noop_converge() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            executor_skips_status_write_for_noop_converge_body(),
        )
        .await
        .unwrap();
    }

    async fn executor_skips_status_write_for_noop_converge_body() {
        // ARRANGE
        let server = TestServer::start();
        let (handler, mut calls) = ScriptedHandler::new(vec![ConvergeAction::Skip]);
        let (timer, mut sleeps) = FakeTimer::new();
        let _handle = reconcile_runtime::executor::spawn(
            server.path(),
            vec![widget_kind()],
            config(),
            timer,
            handler,
        );
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();

        // ACT
        server
            .send_watch(
                &target,
                &event("added", FakeResource::widget("one").build()),
            )
            .await;
        let _call = calls.recv().await.unwrap();
        tokio::task::yield_now().await;

        // ASSERT
        assert_eq!(server.requests().await.len(), 1);
        assert!(calls.try_recv().is_err());
        assert_eq!(drain_sleeps(&mut sleeps), Vec::<u64>::new());
    }

    #[tokio::test]
    async fn executor_watches_multiple_kinds() {
        tokio::time::timeout(TEST_TIMEOUT, executor_watches_multiple_kinds_body())
            .await
            .unwrap();
    }

    async fn executor_watches_multiple_kinds_body() {
        // ARRANGE
        let server = TestServer::start();
        let (handler, mut calls) = ScriptedHandler::new(vec![ConvergeAction::SetFields {
            fields: json!({"exists": true}),
            remove: Vec::new(),
        }]);
        let (timer, _sleeps) = FakeTimer::new();
        let _handle = reconcile_runtime::executor::spawn(
            server.path(),
            vec![widget_kind(), gadget_kind()],
            config(),
            timer,
            handler,
        );
        let targets = server.await_watches(2).await;
        let target = targets[0].clone();
        server
            .enqueue_status(Script::ok(json!({"resource_version": 2_u64})))
            .await;

        // ACT
        server
            .send_watch(&target, &event("added", FakeResource::gadget("g").build()))
            .await;
        let call = calls.recv().await.unwrap();
        let requests = wait_for_requests(&server, 3).await;

        // ASSERT
        assert!(
            targets
                .iter()
                .any(|entry| entry == "/apis/example.test/v1/gadgets?watch=1&from=0")
        );
        assert_eq!(call.kind, "Gadget");
        assert_eq!(call.name, "g");
        assert_eq!(
            requests[2].target,
            "/apis/example.test/v1/gadgets/g/status?uid=1&resource_version=1"
        );
    }

    #[tokio::test]
    async fn executor_reconciles_overflowed_keys_when_queue_is_full() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            executor_reconciles_overflowed_keys_when_queue_is_full_body(),
        )
        .await
        .unwrap();
    }

    async fn executor_reconciles_overflowed_keys_when_queue_is_full_body() {
        // ARRANGE
        let server = TestServer::start();
        let (handler, mut calls) =
            ScriptedHandler::new(vec![ConvergeAction::Skip, ConvergeAction::Skip]);
        let (timer, _sleeps) = FakeTimer::new();
        let mut config = config();
        config.queue_capacity = 1;
        let _handle = reconcile_runtime::executor::spawn(
            server.path(),
            vec![widget_kind()],
            config,
            timer,
            handler,
        );
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();

        // ACT
        server
            .send_watch_batch(
                &target,
                &[
                    event("added", FakeResource::widget("a").build()),
                    event("added", FakeResource::widget("b").build()),
                ],
            )
            .await;
        let first = calls.recv().await.unwrap();
        let second = calls.recv().await.unwrap();

        // ASSERT
        assert_eq!(first.name, "a");
        assert_eq!(second.name, "b");
    }

    #[tokio::test]
    async fn executor_max_attempts_exhaustion_drops_until_next_event() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            executor_max_attempts_exhaustion_drops_until_next_event_body(),
        )
        .await
        .unwrap();
    }

    async fn executor_max_attempts_exhaustion_drops_until_next_event_body() {
        // ARRANGE
        let server = TestServer::start();
        let (handler, mut calls) = ScriptedHandler::new(vec![
            ConvergeAction::Fail,
            ConvergeAction::Fail,
            ConvergeAction::Skip,
        ]);
        let (timer, mut sleeps) = FakeTimer::new();
        let mut config = config();
        config.max_attempts = Some(1);
        let _handle = reconcile_runtime::executor::spawn(
            server.path(),
            vec![widget_kind()],
            config,
            timer,
            handler,
        );
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();

        // ACT
        server
            .send_watch(
                &target,
                &event("added", FakeResource::widget("one").build()),
            )
            .await;
        let first = calls.recv().await.unwrap();
        let second = calls.recv().await.unwrap();
        let mut updated = FakeResource::widget("one");
        updated.resource_version = 2;
        server
            .send_watch(&target, &event("modified", updated.build()))
            .await;
        let third = calls.recv().await.unwrap();

        // ASSERT
        assert_eq!(first.resource_version, 1);
        assert_eq!(second.resource_version, 1);
        assert_eq!(third.resource_version, 2);
        assert_eq!(drain_sleeps(&mut sleeps), vec![100]);
    }

    #[tokio::test]
    async fn executor_conflict_get_not_found_drops_key() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            executor_conflict_get_not_found_drops_key_body(),
        )
        .await
        .unwrap();
    }

    async fn executor_conflict_get_not_found_drops_key_body() {
        // ARRANGE
        let server = TestServer::start();
        let (handler, mut calls) = ScriptedHandler::new(vec![ConvergeAction::SetFields {
            fields: json!({"exists": true}),
            remove: Vec::new(),
        }]);
        let (timer, mut sleeps) = FakeTimer::new();
        let _handle = reconcile_runtime::executor::spawn(
            server.path(),
            vec![widget_kind()],
            config(),
            timer,
            handler,
        );
        let targets = server.await_watches(1).await;
        let target = targets[0].clone();
        server
            .enqueue_status(Script::status(
                409,
                json!({"reason": "Conflict", "message": "stale version"}),
            ))
            .await;
        server
            .enqueue_get(Script::status(
                404,
                json!({"reason": "NotFound", "message": "resource not found"}),
            ))
            .await;

        // ACT
        server
            .send_watch(
                &target,
                &event("added", FakeResource::widget("one").build()),
            )
            .await;
        let _call = calls.recv().await.unwrap();
        let requests = wait_for_requests(&server, 3).await;
        tokio::task::yield_now().await;

        // ASSERT
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[2].method, "GET");
        assert!(calls.try_recv().is_err());
        assert_eq!(drain_sleeps(&mut sleeps), Vec::<u64>::new());
    }
}
