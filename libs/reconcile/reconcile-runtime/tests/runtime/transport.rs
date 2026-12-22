#[cfg(test)]
mod tests {
    use reconcile_client_unix::transport::ApiClient;
    use reconcile_runtime::failure::{ResolveError, RuntimeError};
    use reconcile_runtime::wire::identity::{Precondition, ResourceKey};
    use serde_json::{Value, json};

    use crate::common::{
        FakeResource, Script, TEST_TIMEOUT, TestServer, WatchPlan, default_catalog, gadget_kind,
        widget_kind,
    };

    fn precondition() -> Precondition {
        Precondition {
            uid: 3,
            resource_version: 5,
        }
    }

    fn request_json(body: &[u8]) -> Value {
        serde_json::from_slice(body).unwrap()
    }

    #[tokio::test]
    async fn catalog_fetch_and_kind_resolution() {
        tokio::time::timeout(TEST_TIMEOUT, catalog_fetch_and_kind_resolution_body())
            .await
            .unwrap();
    }

    async fn catalog_fetch_and_kind_resolution_body() {
        // ARRANGE
        let server = TestServer::start();
        server.set_catalog(default_catalog()).await;
        let mut client = ApiClient::connect(server.path()).await.unwrap();

        // ACT
        let catalog = client.catalog().await.unwrap();
        let widget = client
            .resolve_kind("example.test/v1", "Widget")
            .await
            .unwrap();
        let version_error = client
            .resolve_kind("missing.test/v1", "Widget")
            .await
            .unwrap_err();
        let kind_error = client
            .resolve_kind("example.test/v1", "Unknown")
            .await
            .unwrap_err();

        // ASSERT
        assert_eq!(catalog.kinds().len(), 2);
        assert_eq!(widget.plural, "widgets");
        assert_eq!(widget.print_columns, vec!["Ready".to_owned()]);
        assert!(matches!(
            version_error,
            RuntimeError::Resolve(ResolveError::UnknownApiVersion(_))
        ));
        assert!(matches!(
            kind_error,
            RuntimeError::Resolve(ResolveError::UnknownKind { .. })
        ));
        let requests = server.requests().await;
        assert_eq!(requests.len(), 4);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(requests[0].target, "/apis");
    }

    #[tokio::test]
    async fn get_resource_parses_payload_and_not_found_envelope() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            get_resource_parses_payload_and_not_found_envelope_body(),
        )
        .await
        .unwrap();
    }

    async fn get_resource_parses_payload_and_not_found_envelope_body() {
        // ARRANGE
        let server = TestServer::start();
        let resource = FakeResource::widget("one").build();
        server.enqueue_get(Script::ok(resource.clone())).await;
        server
            .enqueue_get(Script::status(
                404,
                json!({"reason": "NotFound", "message": "resource not found"}),
            ))
            .await;
        let mut client = ApiClient::connect(server.path()).await.unwrap();
        let kind = widget_kind();

        // ACT
        let fetched = client.get_resource(&kind, "one").await.unwrap();
        let missing = client.get_resource(&kind, "one").await.unwrap_err();

        // ASSERT
        assert_eq!(fetched.value(), &resource);
        assert!(missing.is_not_found());
        assert_eq!(
            missing.to_string(),
            "API error status 404 (NotFound): resource not found"
        );
        let requests = server.requests().await;
        assert_eq!(requests[0].target, "/apis/example.test/v1/widgets/one");
        assert_eq!(requests[1].target, "/apis/example.test/v1/widgets/one");
    }

    #[tokio::test]
    async fn get_resource_rejects_malformed_and_invalid_json() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            get_resource_rejects_malformed_and_invalid_json_body(),
        )
        .await
        .unwrap();
    }

    async fn get_resource_rejects_malformed_and_invalid_json_body() {
        // ARRANGE
        let server = TestServer::start();
        server
            .enqueue_get(Script::ok(json!({"kind": "Widget"})))
            .await;
        server
            .enqueue_get(Script::Raw {
                status: 200,
                body: String::from("{not json"),
            })
            .await;
        let mut client = ApiClient::connect(server.path()).await.unwrap();
        let kind = widget_kind();

        // ACT
        let malformed = client.get_resource(&kind, "one").await.unwrap_err();
        let json_error = client.get_resource(&kind, "one").await.unwrap_err();

        // ASSERT
        assert!(matches!(malformed, RuntimeError::Decode(_)));
        assert!(matches!(json_error, RuntimeError::Json(_)));
    }

    #[tokio::test]
    async fn list_all_pages_through_continue_tokens() {
        tokio::time::timeout(TEST_TIMEOUT, list_all_pages_through_continue_tokens_body())
            .await
            .unwrap();
    }

    async fn list_all_pages_through_continue_tokens_body() {
        // ARRANGE
        let server = TestServer::start();
        let first = FakeResource::widget("a").build();
        let second = FakeResource::widget("b").build();
        server
            .enqueue_list(Script::ok(json!({
                "items": [first],
                "resource_version": 5_u64,
                "continue": "a"
            })))
            .await;
        server
            .enqueue_list(Script::ok(json!({
                "items": [second],
                "resource_version": 5_u64
            })))
            .await;
        let mut client = ApiClient::connect(server.path()).await.unwrap();

        // ACT
        let snapshot = client.list_all(&widget_kind()).await.unwrap();

        // ASSERT
        assert_eq!(snapshot.items.len(), 2);
        assert_eq!(snapshot.resource_version, 5);
        let key_a = ResourceKey {
            api_version: "example.test/v1".to_owned(),
            kind: "Widget".to_owned(),
            name: "a".to_owned(),
        };
        assert!(snapshot.items.contains_key(&key_a));
        let requests = server.requests().await;
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].target,
            "/apis/example.test/v1/widgets?limit=100"
        );
        assert_eq!(
            requests[1].target,
            "/apis/example.test/v1/widgets?limit=100&continue=a"
        );
    }

    #[tokio::test]
    async fn list_all_retains_earliest_page_version_as_snapshot_cursor() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            list_all_retains_earliest_page_version_as_snapshot_cursor_body(),
        )
        .await
        .unwrap();
    }

    async fn list_all_retains_earliest_page_version_as_snapshot_cursor_body() {
        // ARRANGE
        let server = TestServer::start();
        let first = FakeResource::widget("a").build();
        let second = FakeResource::widget("b").build();
        server
            .enqueue_list(Script::ok(json!({
                "items": [first],
                "resource_version": 3_u64,
                "continue": "a"
            })))
            .await;
        server
            .enqueue_list(Script::ok(json!({
                "items": [second],
                "resource_version": 7_u64
            })))
            .await;
        let mut client = ApiClient::connect(server.path()).await.unwrap();

        // ACT
        let snapshot = client.list_all(&widget_kind()).await.unwrap();

        // ASSERT
        assert_eq!(snapshot.items.len(), 2);
        assert_eq!(snapshot.resource_version, 3);
    }

    #[tokio::test]
    async fn unsafe_names_and_continue_tokens_fail_before_requests() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            unsafe_names_and_continue_tokens_fail_before_requests_body(),
        )
        .await
        .unwrap();
    }

    async fn unsafe_names_and_continue_tokens_fail_before_requests_body() {
        // ARRANGE
        let server = TestServer::start();
        let mut client = ApiClient::connect(server.path()).await.unwrap();
        let kind = widget_kind();

        // ACT
        let name_errors = [
            client.get_resource(&kind, "a?b").await,
            client.get_resource(&kind, "a&b").await,
            client.get_resource(&kind, "a b").await,
            client.get_resource(&kind, "a\u{e9}b").await,
            client.get_resource(&kind, "").await,
        ];
        let token_errors = [
            client.list_page(&kind, 10, Some("a&limit=1")).await,
            client.list_page(&kind, 10, Some("a b")).await,
            client.list_page(&kind, 10, Some("")).await,
        ];

        // ASSERT
        assert!(name_errors.iter().all(|result| {
            result
                .as_ref()
                .is_err_and(|error| error.to_string().contains("invalid resource name"))
        }));
        assert!(token_errors.iter().all(|result| {
            result
                .as_ref()
                .is_err_and(|error| error.to_string().contains("invalid continue token"))
        }));
        assert!(server.requests().await.is_empty());
    }

    #[tokio::test]
    async fn list_all_rejects_repeated_continue_token() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            list_all_rejects_repeated_continue_token_body(),
        )
        .await
        .unwrap();
    }

    async fn list_all_rejects_repeated_continue_token_body() {
        // ARRANGE
        let server = TestServer::start();
        let page = Script::ok(json!({
            "items": [],
            "resource_version": 2_u64,
            "continue": "same"
        }));
        server.enqueue_list(page.clone()).await;
        server.enqueue_list(page).await;
        let mut client = ApiClient::connect(server.path()).await.unwrap();

        // ACT
        let error = client.list_all(&widget_kind()).await.unwrap_err();

        // ASSERT
        assert!(matches!(&error, RuntimeError::Decode(message) if message.contains("continue")));
        assert_eq!(server.requests().await.len(), 2);
    }

    #[tokio::test]
    async fn list_all_parses_null_continue_and_rejects_bad_shapes() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            list_all_parses_null_continue_and_rejects_bad_shapes_body(),
        )
        .await
        .unwrap();
    }

    async fn list_all_parses_null_continue_and_rejects_bad_shapes_body() {
        // ARRANGE
        let server = TestServer::start();
        server
            .enqueue_list(Script::ok(json!({
                "items": [],
                "resource_version": 1_u64,
                "continue": null
            })))
            .await;
        server
            .enqueue_list(Script::ok(
                json!({"items": [], "resource_version": 1_u64, "continue": 4_u64}),
            ))
            .await;
        let mut client = ApiClient::connect(server.path()).await.unwrap();

        // ACT
        let empty = client.list_all(&widget_kind()).await.unwrap();
        let bad_continue = client.list_all(&widget_kind()).await.unwrap_err();

        // ASSERT
        assert!(empty.items.is_empty());
        assert_eq!(empty.resource_version, 1);
        assert!(bad_continue.to_string().contains("continue"));
    }

    #[tokio::test]
    async fn write_helpers_send_preconditions_and_parse_versions() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            write_helpers_send_preconditions_and_parse_versions_body(),
        )
        .await
        .unwrap();
    }

    async fn write_helpers_send_preconditions_and_parse_versions_body() {
        // ARRANGE
        let server = TestServer::start();
        server
            .enqueue_finalizers(Script::ok(json!({
                "api_version": "example.test/v1",
                "kind": "Widget",
                "name": "one",
                "resource_version": 7_u64
            })))
            .await;
        server
            .enqueue_status(Script::ok(json!({"resource_version": 8_u64})))
            .await;
        server
            .enqueue_delete(Script::ok(json!({
                "api_version": "example.test/v1",
                "kind": "Widget",
                "name": "one"
            })))
            .await;
        let mut client = ApiClient::connect(server.path()).await.unwrap();
        let kind = widget_kind();

        // ACT
        let finalizer_version = client
            .update_finalizers(
                &kind,
                "one",
                precondition(),
                &["f.test/a".to_owned(), "f.test/b".to_owned()],
            )
            .await
            .unwrap();
        let status_version = client
            .update_status(
                &kind,
                "one",
                Precondition {
                    uid: 3,
                    resource_version: 7,
                },
                4,
                json!({"ready": true}),
            )
            .await
            .unwrap();
        client
            .delete_resource(
                &kind,
                "one",
                Precondition {
                    uid: 3,
                    resource_version: 8,
                },
            )
            .await
            .unwrap();

        // ASSERT
        assert_eq!(finalizer_version, 7);
        assert_eq!(status_version, 8);
        let requests = server.requests().await;
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[0].method, "PUT");
        assert_eq!(
            requests[0].target,
            "/apis/example.test/v1/widgets/one/finalizers?uid=3&resource_version=5"
        );
        assert_eq!(
            request_json(&requests[0].body),
            json!({"finalizers": ["f.test/a", "f.test/b"]})
        );
        assert_eq!(requests[1].method, "PUT");
        assert_eq!(
            requests[1].target,
            "/apis/example.test/v1/widgets/one/status?uid=3&resource_version=7"
        );
        assert_eq!(
            request_json(&requests[1].body),
            json!({"observed_generation": 4_u64, "status": {"ready": true}})
        );
        assert_eq!(requests[2].method, "DELETE");
        assert_eq!(
            requests[2].target,
            "/apis/example.test/v1/widgets/one?uid=3&resource_version=8"
        );
        assert_eq!(requests[2].body, Vec::<u8>::new());
    }

    #[tokio::test]
    async fn write_helpers_surface_conflict_not_found_and_gone_envelopes() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            write_helpers_surface_conflict_not_found_and_gone_envelopes_body(),
        )
        .await
        .unwrap();
    }

    async fn write_helpers_surface_conflict_not_found_and_gone_envelopes_body() {
        // ARRANGE
        let server = TestServer::start();
        server
            .enqueue_status(Script::status(
                409,
                json!({
                    "reason": "Conflict",
                    "message": "stale version",
                    "details": {"uid": 3_u64, "resource_version": 9_u64}
                }),
            ))
            .await;
        server
            .enqueue_finalizers(Script::status(
                404,
                json!({"reason": "NotFound", "message": "resource not found"}),
            ))
            .await;
        server
            .enqueue_delete(Script::status(
                410,
                json!({"reason": "Gone", "message": "watch expired"}),
            ))
            .await;
        let mut client = ApiClient::connect(server.path()).await.unwrap();
        let kind = widget_kind();

        // ACT
        let conflict = client
            .update_status(&kind, "one", precondition(), 1, json!({}))
            .await
            .unwrap_err();
        let not_found = client
            .update_finalizers(&kind, "one", precondition(), &[])
            .await
            .unwrap_err();
        let gone = client
            .delete_resource(&kind, "one", precondition())
            .await
            .unwrap_err();

        // ASSERT
        assert!(conflict.is_conflict());
        assert!(matches!(
            &conflict,
            RuntimeError::Api(error)
                if error.status == 409
                    && error.reason.as_deref() == Some("Conflict")
                    && error.details == Some(json!({"uid": 3_u64, "resource_version": 9_u64}))
        ));
        assert!(not_found.is_not_found());
        assert!(gone.is_gone());
    }

    #[tokio::test]
    async fn watch_reports_gone_status_as_api_error() {
        tokio::time::timeout(TEST_TIMEOUT, watch_reports_gone_status_as_api_error_body())
            .await
            .unwrap();
    }

    async fn watch_reports_gone_status_as_api_error_body() {
        // ARRANGE
        let server = TestServer::start();
        server
            .enqueue_watch(WatchPlan::Response(Script::status(
                410,
                json!({"reason": "Gone", "message": "watch cursor expired"}),
            )))
            .await;
        let mut client = ApiClient::connect(server.path()).await.unwrap();

        // ACT
        let error = client.watch(&widget_kind(), 0).await.err().unwrap();

        // ASSERT
        assert!(error.is_gone());
        let requests = server.requests().await;
        assert_eq!(
            requests[0].target,
            "/apis/example.test/v1/widgets?watch=1&from=0"
        );
    }

    #[tokio::test]
    async fn resolve_kind_rejects_malformed_catalog_payload() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            resolve_kind_rejects_malformed_catalog_payload_body(),
        )
        .await
        .unwrap();
    }

    async fn resolve_kind_rejects_malformed_catalog_payload_body() {
        // ARRANGE
        let server = TestServer::start();
        server.set_catalog(json!({"kinds": "oops"})).await;
        let mut client = ApiClient::connect(server.path()).await.unwrap();

        // ACT
        let error = client
            .resolve_kind("example.test/v1", "Widget")
            .await
            .unwrap_err();

        // ASSERT
        assert!(matches!(
            error,
            RuntimeError::Resolve(ResolveError::MalformedCatalog(_))
        ));
    }

    #[tokio::test]
    async fn get_resource_uses_resolved_plural_collection() {
        tokio::time::timeout(
            TEST_TIMEOUT,
            get_resource_uses_resolved_plural_collection_body(),
        )
        .await
        .unwrap();
    }

    async fn get_resource_uses_resolved_plural_collection_body() {
        // ARRANGE
        let server = TestServer::start();
        let kind = gadget_kind();
        server
            .enqueue_get(Script::ok(FakeResource::gadget("g").build()))
            .await;
        let mut client = ApiClient::connect(server.path()).await.unwrap();

        // ACT
        let resource = client.get_resource(&kind, "g").await.unwrap();

        // ASSERT
        assert_eq!(resource.kind(), "Gadget");
        assert_eq!(
            server.requests().await[0].target,
            "/apis/example.test/v1/gadgets/g"
        );
    }
}
