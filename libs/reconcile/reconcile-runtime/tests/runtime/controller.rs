#[cfg(test)]
mod tests {
    use alloc::collections::VecDeque;
    use core::time::Duration;

    use reconcile_runtime::controller::{Context, Handler};
    use reconcile_runtime::{Outcome, Resource, RuntimeError};
    use serde_json::{Value, json};
    use tokio::sync::mpsc;

    use crate::common::{
        FakeResource, FakeTimer, Script, TestServer, drain_sleeps, gadget_kind, request_json,
        resource_event, runtime_config, wait_for_requests, widget_event, widget_kind,
    };

    enum Action {
        Done,
        RequeueAfter(u64),
        RequeueImmediate,
        Fail,
        Finalizer,
        RemoveFinalizer,
        Status(StatusWrite),
    }

    struct StatusWrite {
        observed_generation: u64,
        status: Value,
    }

    struct Call {
        api_version: String,
        kind: String,
        name: String,
        resource_version: u64,
        deleting: bool,
    }

    struct ScriptedHandler {
        actions: VecDeque<Action>,
        calls: mpsc::UnboundedSender<Call>,
    }

    impl ScriptedHandler {
        fn new(actions: Vec<Action>) -> (Self, mpsc::UnboundedReceiver<Call>) {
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
        async fn reconcile<'a>(
            &'a mut self,
            resource: Resource,
            mut context: Context<'a>,
        ) -> Result<Outcome, RuntimeError> {
            let call = Call {
                api_version: resource.api_version().to_owned(),
                kind: resource.kind().to_owned(),
                name: resource.name().to_owned(),
                resource_version: resource.resource_version(),
                deleting: resource.is_deleting(),
            };
            let _result = self.calls.send(call);
            let action = self.actions.pop_front().unwrap_or(Action::Done);
            match action {
                Action::Done => Ok(Outcome::Done),
                Action::RequeueAfter(delay) => Ok(requeue_after(delay)),
                Action::RequeueImmediate => Ok(Outcome::RequeueImmediate),
                Action::Fail => Err(RuntimeError::Other(String::from("callback failure"))),
                Action::Finalizer => add_finalizer(&resource, &mut context).await,
                Action::RemoveFinalizer => remove_finalizer(&resource, &mut context).await,
                Action::Status(update) => write(&resource, &mut context, update).await,
            }
        }
    }

    fn requeue_after(delay: u64) -> Outcome {
        Outcome::RequeueAfter(Duration::from_millis(delay))
    }

    async fn add_finalizer(
        resource: &Resource,
        context: &mut Context<'_>,
    ) -> Result<Outcome, RuntimeError> {
        let mut finalizers = resource
            .finalizers()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if !finalizers.iter().any(|item| item == "f.test/a") {
            finalizers.push(String::from("f.test/a"));
        }
        context.update_finalizers(resource, &finalizers).await?;

        Ok(Outcome::Done)
    }

    async fn remove_finalizer(
        resource: &Resource,
        context: &mut Context<'_>,
    ) -> Result<Outcome, RuntimeError> {
        let finalizers = resource
            .finalizers()
            .into_iter()
            .filter(|item| *item != "f.test/a")
            .map(str::to_owned)
            .collect::<Vec<_>>();
        context.update_finalizers(resource, &finalizers).await?;

        Ok(Outcome::Done)
    }

    async fn write(
        resource: &Resource,
        context: &mut Context<'_>,
        update: StatusWrite,
    ) -> Result<Outcome, RuntimeError> {
        context
            .update_status(resource, update.observed_generation, update.status)
            .await?;

        Ok(Outcome::Done)
    }

    #[tokio::test]
    async fn controller_writes_finalizers_and_status_with_preconditions() {
        crate::timed! {
            // ARRANGE
            let server = TestServer::start();
            let (handler, mut calls) = ScriptedHandler::new(vec![
                Action::Finalizer,
                Action::Status(StatusWrite {
                    observed_generation: 1,
                    status: json!({"ready": true, "conditions": [{"type": "Ready"}]}),
                }),
            ]);
            let (timer, _sleeps) = FakeTimer::new();
            let _handle = reconcile_runtime::controller::spawn(
                server.path(),
                vec![widget_kind()],
                runtime_config(),
                timer,
                handler,
            );
            let targets = server.await_watches(1).await;
            let target = targets[0].clone();
            server
                .enqueue_finalizers(Script::ok(json!({
                    "api_version": "example.test/v1",
                    "kind": "Widget",
                    "name": "one",
                    "resource_version": 2_u64
                })))
                .await;

            // ACT
            server
                .send_watch(&target, &widget_event("added", "one", 1))
                .await;
            let first_call = calls.recv().await.unwrap();
            let _pending = wait_for_requests(&server, 2).await;
            let mut updated = FakeResource::widget("one");
            updated.resource_version = 2;
            updated.finalizers = vec![String::from("f.test/a")];
            server
                .enqueue_status(Script::ok(json!({"resource_version": 3_u64})))
                .await;
            server
                .send_watch(
                    &target,
                    &json!({"type": "modified", "resource": updated.build()}),
                )
                .await;
            let second_call = calls.recv().await.unwrap();
            let requests = wait_for_requests(&server, 3).await;

            // ASSERT
            assert_eq!(first_call.name, "one");
            assert_eq!(first_call.resource_version, 1);
            assert_eq!(first_call.kind, "Widget");
            assert_eq!(first_call.api_version, "example.test/v1");
            assert!(!first_call.deleting);
            assert_eq!(second_call.resource_version, 2);
            assert_eq!(requests.len(), 3);
            assert_eq!(requests[0].method, "GET");
            assert_eq!(
                requests[0].target,
                "/apis/example.test/v1/widgets?watch=1&from=0"
            );
            assert_eq!(requests[1].method, "PUT");
            assert_eq!(
                requests[1].target,
                "/apis/example.test/v1/widgets/one/finalizers?uid=1&resource_version=1"
            );
            assert_eq!(
                request_json(&requests[1].body),
                json!({"finalizers": ["f.test/a"]})
            );
            assert_eq!(requests[2].method, "PUT");
            assert_eq!(
                requests[2].target,
                "/apis/example.test/v1/widgets/one/status?uid=1&resource_version=2"
            );
            assert_eq!(
                request_json(&requests[2].body),
                json!({
                    "observed_generation": 1_u64,
                    "status": {"ready": true, "conditions": [{"type": "Ready"}]}
                })
            );
        }
        .await;
    }

    #[tokio::test]
    async fn controller_conflict_rereads_fresh_resource_and_requeues() {
        crate::timed! {
            // ARRANGE
            let server = TestServer::start();
            let (handler, mut calls) =
                ScriptedHandler::new(vec![Action::Finalizer, Action::Finalizer]);
            let (timer, mut sleeps) = FakeTimer::new();
            let _handle = reconcile_runtime::controller::spawn(
                server.path(),
                vec![widget_kind()],
                runtime_config(),
                timer,
                handler,
            );
            let targets = server.await_watches(1).await;
            let target = targets[0].clone();
            server
                .enqueue_finalizers(Script::status(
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
            server.enqueue_get(Script::ok(latest.build())).await;
            server
                .enqueue_finalizers(Script::ok(json!({"resource_version": 3_u64})))
                .await;

            // ACT
            server
                .send_watch(&target, &widget_event("added", "one", 1))
                .await;
            let first_call = calls.recv().await.unwrap();
            let second_call = calls.recv().await.unwrap();
            let requests = wait_for_requests(&server, 4).await;

            // ASSERT
            assert_eq!(first_call.resource_version, 1);
            assert_eq!(second_call.resource_version, 2);
            assert_eq!(drain_sleeps(&mut sleeps), Vec::<u64>::new());
            assert_eq!(requests.len(), 4);
            assert_eq!(
                requests[1].target,
                "/apis/example.test/v1/widgets/one/finalizers?uid=1&resource_version=1"
            );
            assert_eq!(requests[2].method, "GET");
            assert_eq!(requests[2].target, "/apis/example.test/v1/widgets/one");
            assert_eq!(
                requests[3].target,
                "/apis/example.test/v1/widgets/one/finalizers?uid=1&resource_version=2"
            );
        }
        .await;
    }

    #[tokio::test]
    async fn controller_honors_requeue_outcomes() {
        crate::timed! {
            // ARRANGE
            let server = TestServer::start();
            let (handler, mut calls) = ScriptedHandler::new(vec![
                Action::RequeueAfter(250),
                Action::RequeueImmediate,
                Action::Done,
            ]);
            let (timer, mut sleeps) = FakeTimer::new();
            let _handle = reconcile_runtime::controller::spawn(
                server.path(),
                vec![widget_kind()],
                runtime_config(),
                timer,
                handler,
            );
            let targets = server.await_watches(1).await;
            let target = targets[0].clone();

            // ACT
            server
                .send_watch(&target, &widget_event("added", "one", 1))
                .await;
            let first_call = calls.recv().await.unwrap();
            let second_call = calls.recv().await.unwrap();
            let third_call = calls.recv().await.unwrap();
            let delays = drain_sleeps(&mut sleeps);

            // ASSERT
            assert_eq!(first_call.resource_version, 1);
            assert_eq!(second_call.resource_version, 1);
            assert_eq!(third_call.resource_version, 1);
            assert_eq!(delays, vec![250]);
            assert_eq!(server.requests().await.len(), 1);
        }
        .await;
    }

    #[tokio::test]
    async fn controller_error_requeues_with_exponential_backoff() {
        crate::timed! {
            // ARRANGE
            let server = TestServer::start();
            let (handler, mut calls) =
                ScriptedHandler::new(vec![Action::Fail, Action::Fail, Action::Done]);
            let (timer, mut sleeps) = FakeTimer::new();
            let _handle = reconcile_runtime::controller::spawn(
                server.path(),
                vec![widget_kind()],
                runtime_config(),
                timer,
                handler,
            );
            let targets = server.await_watches(1).await;
            let target = targets[0].clone();

            // ACT
            server
                .send_watch(&target, &widget_event("added", "one", 1))
                .await;
            let _first_call = calls.recv().await.unwrap();
            let _second_call = calls.recv().await.unwrap();
            let _third_call = calls.recv().await.unwrap();
            let delays = drain_sleeps(&mut sleeps);

            // ASSERT
            assert_eq!(delays, vec![100, 200]);
            assert_eq!(server.requests().await.len(), 1);
        }
        .await;
    }

    #[tokio::test]
    async fn controller_drops_queued_key_deleted_before_reconcile() {
        crate::timed! {
            // ARRANGE
            let server = TestServer::start();
            let (handler, mut calls) = ScriptedHandler::new(Vec::new());
            let (timer, mut sleeps) = FakeTimer::new();
            let _handle = reconcile_runtime::controller::spawn(
                server.path(),
                vec![widget_kind()],
                runtime_config(),
                timer,
                handler,
            );
            let targets = server.await_watches(1).await;
            let target = targets[0].clone();
            server
                .enqueue_get(Script::status(
                    404,
                    json!({"reason": "NotFound", "message": "resource not found"}),
                ))
                .await;
            let added = widget_event("added", "one", 1);
            let deleted = widget_event("deleted", "one", 1);

            // ACT
            server.send_watch_batch(&target, &[added, deleted]).await;
            let requests = wait_for_requests(&server, 2).await;
            tokio::task::yield_now().await;

            // ASSERT
            assert_eq!(requests[1].method, "GET");
            assert_eq!(requests[1].target, "/apis/example.test/v1/widgets/one");
            assert!(calls.try_recv().is_err());
            assert_eq!(drain_sleeps(&mut sleeps), Vec::<u64>::new());
        }
        .await;
    }

    #[tokio::test]
    async fn controller_reconciles_multiple_kinds() {
        crate::timed! {
            // ARRANGE
            let server = TestServer::start();
            let (handler, mut calls) = ScriptedHandler::new(vec![Action::Done, Action::Done]);
            let (timer, _sleeps) = FakeTimer::new();
            let _handle = reconcile_runtime::controller::spawn(
                server.path(),
                vec![widget_kind(), gadget_kind()],
                runtime_config(),
                timer,
                handler,
            );
            let targets = server.await_watches(2).await;

            // ACT
            let watch_target = targets[0].clone();
            server
                .send_watch(&watch_target, &widget_event("added", "w", 1))
                .await;
            let widget_call = calls.recv().await.unwrap();
            server
                .send_watch(
                    &watch_target,
                    &resource_event("added", FakeResource::gadget, "g", 1),
                )
                .await;
            let gadget_call = calls.recv().await.unwrap();

            // ASSERT
            assert!(
                targets
                    .iter()
                    .any(|target| target == "/apis/example.test/v1/gadgets?watch=1&from=0")
            );
            assert_eq!(widget_call.kind, "Widget");
            assert_eq!(widget_call.name, "w");
            assert_eq!(gadget_call.kind, "Gadget");
            assert_eq!(gadget_call.name, "g");
        }
        .await;
    }

    #[tokio::test]
    async fn controller_conflict_backoff_after_conflict_bucket_exhausted() {
        crate::timed! {
            // ARRANGE
            let server = TestServer::start();
            let (handler, mut calls) = ScriptedHandler::new(vec![
                Action::Finalizer,
                Action::Finalizer,
                Action::Finalizer,
            ]);
            let (timer, mut sleeps) = FakeTimer::new();
            let mut config = runtime_config();
            config.conflict_burst = 1;
            config.conflict_rate_per_sec = 0;
            let _handle = reconcile_runtime::controller::spawn(
                server.path(),
                vec![widget_kind()],
                config,
                timer,
                handler,
            );
            let targets = server.await_watches(1).await;
            let target = targets[0].clone();
            server
                .enqueue_finalizers(Script::status(
                    409,
                    json!({"reason": "Conflict", "message": "stale version"}),
                ))
                .await;
            let mut second = FakeResource::widget("one");
            second.resource_version = 2;
            server.enqueue_get(Script::ok(second.build())).await;
            server
                .enqueue_finalizers(Script::status(
                    409,
                    json!({"reason": "Conflict", "message": "stale version"}),
                ))
                .await;
            let mut third = FakeResource::widget("one");
            third.resource_version = 3;
            server.enqueue_get(Script::ok(third.build())).await;
            server
                .enqueue_finalizers(Script::ok(json!({"resource_version": 4_u64})))
                .await;

            // ACT
            server
                .send_watch(&target, &widget_event("added", "one", 1))
                .await;
            let first = calls.recv().await.unwrap();
            let second_call = calls.recv().await.unwrap();
            let third_call = calls.recv().await.unwrap();
            let requests = wait_for_requests(&server, 6).await;

            // ASSERT
            assert_eq!(first.resource_version, 1);
            assert_eq!(second_call.resource_version, 2);
            assert_eq!(third_call.resource_version, 3);
            assert_eq!(drain_sleeps(&mut sleeps), vec![100]);
            assert_eq!(requests.len(), 6);
            assert_eq!(requests[2].method, "GET");
            assert_eq!(requests[4].method, "GET");
        }
        .await;
    }

    #[tokio::test]
    async fn controller_max_attempts_exhaustion_drops_key_until_next_event() {
        crate::timed! {
            // ARRANGE
            let server = TestServer::start();
            let (handler, mut calls) =
                ScriptedHandler::new(vec![Action::Fail, Action::Fail, Action::Done]);
            let (timer, mut sleeps) = FakeTimer::new();
            let mut config = runtime_config();
            config.max_attempts = Some(1);
            let _handle = reconcile_runtime::controller::spawn(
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
                .send_watch(&target, &widget_event("added", "one", 1))
                .await;
            let first = calls.recv().await.unwrap();
            let second = calls.recv().await.unwrap();
            server
                .send_watch(&target, &widget_event("modified", "one", 2))
                .await;
            let third = calls.recv().await.unwrap();

            // ASSERT
            assert_eq!(first.resource_version, 1);
            assert_eq!(second.resource_version, 1);
            assert_eq!(third.resource_version, 2);
            assert_eq!(drain_sleeps(&mut sleeps), vec![100]);
        }
        .await;
    }

    #[tokio::test]
    async fn controller_reconciles_modified_event_with_deletion_timestamp() {
        crate::timed! {
            // ARRANGE
            let server = TestServer::start();
            let (handler, mut calls) = ScriptedHandler::new(vec![Action::RemoveFinalizer]);
            let (timer, _sleeps) = FakeTimer::new();
            let _handle = reconcile_runtime::controller::spawn(
                server.path(),
                vec![widget_kind()],
                runtime_config(),
                timer,
                handler,
            );
            let targets = server.await_watches(1).await;
            let target = targets[0].clone();
            server
                .enqueue_finalizers(Script::ok(json!({
                    "api_version": "example.test/v1",
                    "kind": "Widget",
                    "name": "one",
                    "resource_version": 6_u64
                })))
                .await;
            let mut deleting = FakeResource::widget("one");
            deleting.resource_version = 5;
            deleting.deletion_timestamp = Some(50);
            deleting.finalizers = vec![String::from("f.test/a")];

            // ACT
            server
                .send_watch(
                    &target,
                    &json!({"type": "modified", "resource": deleting.build()}),
                )
                .await;
            let call = calls.recv().await.unwrap();
            let requests = wait_for_requests(&server, 2).await;

            // ASSERT
            assert!(call.deleting);
            assert_eq!(call.name, "one");
            assert_eq!(call.resource_version, 5);
            assert_eq!(requests[1].method, "PUT");
            assert_eq!(
                requests[1].target,
                "/apis/example.test/v1/widgets/one/finalizers?uid=1&resource_version=5"
            );
            assert_eq!(
                request_json(&requests[1].body),
                json!({"finalizers": []})
            );
        }
        .await;
    }

    #[tokio::test]
    async fn controller_conflict_get_not_found_drops_key() {
        crate::timed! {
            // ARRANGE
            let server = TestServer::start();
            let (handler, mut calls) = ScriptedHandler::new(vec![Action::Finalizer]);
            let (timer, mut sleeps) = FakeTimer::new();
            let _handle = reconcile_runtime::controller::spawn(
                server.path(),
                vec![widget_kind()],
                runtime_config(),
                timer,
                handler,
            );
            let targets = server.await_watches(1).await;
            let target = targets[0].clone();
            server
                .enqueue_finalizers(Script::status(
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
                .send_watch(&target, &widget_event("added", "one", 1))
                .await;
            let _call = calls.recv().await.unwrap();
            let requests = wait_for_requests(&server, 3).await;
            tokio::task::yield_now().await;

            // ASSERT
            assert_eq!(requests.len(), 3);
            assert_eq!(requests[2].method, "GET");
            assert_eq!(requests[2].target, "/apis/example.test/v1/widgets/one");
            assert!(calls.try_recv().is_err());
            assert_eq!(drain_sleeps(&mut sleeps), Vec::<u64>::new());
        }
        .await;
    }

    #[tokio::test]
    async fn controller_reconciles_overflowed_keys_when_queue_is_full() {
        crate::timed! {
            // ARRANGE
            let server = TestServer::start();
            let (handler, mut calls) = ScriptedHandler::new(vec![Action::Done, Action::Done]);
            let (timer, _sleeps) = FakeTimer::new();
            let mut config = runtime_config();
            config.queue_capacity = 1;
            let _handle = reconcile_runtime::controller::spawn(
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
                    &[widget_event("added", "a", 1), widget_event("added", "b", 2)],
                )
                .await;
            let first = calls.recv().await.unwrap();
            let second = calls.recv().await.unwrap();

            // ASSERT
            assert_eq!(first.name, "a");
            assert_eq!(second.name, "b");
        }
        .await;
    }

    #[tokio::test]
    async fn controller_discards_deleted_pending_key_when_queue_is_full() {
        crate::timed! {
            // ARRANGE
            let server = TestServer::start();
            let (handler, mut calls) = ScriptedHandler::new(vec![Action::Done, Action::Done]);
            let (timer, _sleeps) = FakeTimer::new();
            let mut config = runtime_config();
            config.queue_capacity = 1;
            let _handle = reconcile_runtime::controller::spawn(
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
                        widget_event("added", "a", 1),
                        widget_event("added", "b", 2),
                        widget_event("deleted", "b", 2),
                    ],
                )
                .await;
            let first = calls.recv().await.unwrap();
            server
                .send_watch(&target, &widget_event("added", "c", 3))
                .await;
            let second = calls.recv().await.unwrap();
            let requests = server.requests().await;

            // ASSERT
            assert_eq!(first.name, "a");
            assert_eq!(second.name, "c");
            assert_eq!(second.resource_version, 3);
            assert!(
                requests
                    .iter()
                    .all(|request| !request.target.ends_with("/widgets/b")),
                "deleted pending key b must not be fetched: {requests:?}"
            );
        }
        .await;
    }
}
