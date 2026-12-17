//! HTTP/2 transport route, query, limit and error tests over a Unix socket.

pub mod common;

#[cfg(test)]
mod tests {
    use hyper::StatusCode;
    use reconcile_api::api::{Limits, WatchPolicy};
    use serde_json::{Value, json};

    use super::common::{
        API_VERSION_STR, Client, HttpResponse, TestServer, api, api_with, apply_body,
        collect_response, document, fixed_clock, send, status_body,
    };

    fn json_of(response: &HttpResponse) -> Value {
        assert_eq!(response.content_type.as_deref(), Some("application/json"));

        response.json()
    }

    fn error_reason(response: &HttpResponse) -> String {
        let value = json_of(response);
        let reason = value.get("reason").and_then(Value::as_str).unwrap();

        reason.to_owned()
    }

    fn invalid_errors(response: &HttpResponse) -> Vec<(String, String)> {
        let value = json_of(response);
        value
            .get("details")
            .and_then(|details| details.get("errors"))
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|entry| {
                let field = entry.get("field").and_then(Value::as_str).unwrap();
                let reason = entry.get("reason").and_then(Value::as_str).unwrap();

                (field.to_owned(), reason.to_owned())
            })
            .collect()
    }

    fn assert_bad_request(response: &HttpResponse) {
        assert_eq!(response.status, StatusCode::BAD_REQUEST);
        assert_eq!(error_reason(response), "BadRequest");
    }

    async fn send_queries(server: &TestServer, paths: &[&str]) -> Vec<HttpResponse> {
        let mut responses = Vec::new();
        for path in paths {
            responses.push(send(server, "GET", path, None).await);
        }

        responses
    }

    fn assert_bad_requests(responses: &[HttpResponse]) {
        for response in responses {
            assert_bad_request(response);
        }
    }

    fn item_names(list: &Value) -> Vec<String> {
        list.get("items")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|item| item.get("name").and_then(Value::as_str).unwrap().to_owned())
            .collect()
    }

    #[tokio::test]
    async fn catalog_returns_json_with_expected_content_type_and_kinds() {
        // ARRANGE
        let server = TestServer::start(api());

        // ACT
        let response = send(&server, "GET", "/apis", None).await;

        // ASSERT
        assert_eq!(response.status, StatusCode::OK);
        assert_eq!(
            json_of(&response),
            json!({
                "kinds": [
                    {
                        "api_version": "muak.dev/v1",
                        "kind": "Test",
                        "plural": "tests",
                        "singular": "test",
                        "short_names": ["ts"],
                        "status": true,
                        "deprecated": false,
                        "print_columns": ["READY", "VALUE", "LABEL"],
                    },
                    {
                        "api_version": "muak.dev/v1",
                        "kind": "NoStatus",
                        "plural": "nostatuses",
                        "singular": "nostatus",
                        "short_names": [],
                        "status": false,
                        "deprecated": false,
                        "print_columns": [],
                    },
                    {
                        "api_version": "muak.dev/v1",
                        "kind": "Pair",
                        "plural": "pairs",
                        "singular": "pair",
                        "short_names": ["pr"],
                        "status": false,
                        "deprecated": false,
                        "print_columns": [],
                    },
                ],
            })
        );
    }

    #[tokio::test]
    async fn apply_fetches_resources_lists_and_resolves_aliases() {
        // ARRANGE
        let server = TestServer::start(api());
        let body = apply_body(&[
            document(API_VERSION_STR, "Test", "first", json!({ "value": 1_u64 })),
            document(API_VERSION_STR, "Pair", "second", json!({ "value": 2_u64 })),
        ]);

        // ACT
        let applied = send(&server, "POST", "/apply", Some(body)).await;
        let resource = send(&server, "GET", "/apis/muak.dev/v1/tests/first", None).await;
        let pair = send(&server, "GET", "/apis/muak.dev/v1/pairs/second", None).await;
        let alias = send(&server, "GET", "/apis/muak.dev/v1/ts/first", None).await;
        let singular = send(&server, "GET", "/apis/muak.dev/v1/test/first", None).await;
        let list = send(&server, "GET", "/apis/muak.dev/v1/tests", None).await;
        let unknown_kind = send(&server, "GET", "/apis/muak.dev/v1/ghosts/first", None).await;
        let wrong_version = send(&server, "GET", "/apis/muak.dev/v2/tests/first", None).await;
        let missing = send(&server, "GET", "/apis/muak.dev/v1/tests/missing", None).await;

        // ASSERT
        assert_eq!(applied.status, StatusCode::OK);
        assert_eq!(
            json_of(&applied),
            json!({
                "created": [
                    { "api_version": "muak.dev/v1", "kind": "Test", "name": "first" },
                    { "api_version": "muak.dev/v1", "kind": "Pair", "name": "second" },
                ],
                "updated": [],
                "deleted": [],
                "resource_version": 2_u64,
            })
        );
        assert_eq!(resource.status, StatusCode::OK);
        assert_eq!(
            json_of(&resource),
            json!({
                "api_version": "muak.dev/v1",
                "kind": "Test",
                "name": "first",
                "uid": 1_u64,
                "generation": 1_u64,
                "resource_version": 1_u64,
                "observed_generation": 0_u64,
                "deletion_timestamp": null,
                "finalizers": [],
                "owner_refs": [],
                "created_at": 5_u64,
                "updated_at": 5_u64,
                "spec": { "value": 1_u64 },
                "status": { "ready": false },
            })
        );
        assert_eq!(
            json_of(&pair),
            json!({
                "api_version": "muak.dev/v1",
                "kind": "Pair",
                "name": "second",
                "uid": 2_u64,
                "generation": 1_u64,
                "resource_version": 2_u64,
                "observed_generation": 0_u64,
                "deletion_timestamp": null,
                "finalizers": [],
                "owner_refs": [],
                "created_at": 5_u64,
                "updated_at": 5_u64,
                "spec": { "value": 2_u64 },
            })
        );
        assert!(json_of(&pair).get("status").is_none());
        assert_eq!(json_of(&alias), json_of(&resource));
        assert_eq!(json_of(&singular), json_of(&resource));
        let listed = json_of(&list);
        assert_eq!(item_names(&listed), vec!["first"]);
        assert_eq!(listed.get("resource_version"), Some(&json!(2_u64)));
        assert!(listed.get("continue").is_none());
        assert_eq!(unknown_kind.status, StatusCode::NOT_FOUND);
        assert_eq!(error_reason(&unknown_kind), "NotFound");
        assert_eq!(wrong_version.status, StatusCode::NOT_FOUND);
        assert_eq!(error_reason(&wrong_version), "NotFound");
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
        assert_eq!(error_reason(&missing), "NotFound");
    }

    #[tokio::test]
    async fn apply_reports_validation_failures_and_envelope_errors() {
        // ARRANGE
        let server = TestServer::start(api());
        let pair_body = apply_body(&[document(
            API_VERSION_STR,
            "Pair",
            "pair",
            json!({ "value": 0_u64 }),
        )]);
        let atomic_body = apply_body(&[
            document(API_VERSION_STR, "Test", "atomic", json!({ "value": 1_u64 })),
            document(API_VERSION_STR, "Pair", "pair", json!({ "value": 0_u64 })),
        ]);
        let extra_spec = apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64, "extra": true }),
        )]);
        let unknown_key = apply_body(&[json!({
            "api_version": API_VERSION_STR,
            "kind": "Test",
            "name": "first",
            "spec": { "value": 1_u64 },
            "extra": 1_u64,
        })]);
        let missing_spec = apply_body(&[json!({
            "api_version": API_VERSION_STR,
            "kind": "Test",
            "name": "first",
        })]);
        let duplicates = apply_body(&[
            document(API_VERSION_STR, "Test", "first", json!({ "value": 1_u64 })),
            document(API_VERSION_STR, "Test", "first", json!({ "value": 2_u64 })),
        ]);

        // ACT
        let invalid_pair = send(&server, "POST", "/apply", Some(pair_body)).await;
        let atomic = send(&server, "POST", "/apply", Some(atomic_body)).await;
        let extra = send(&server, "POST", "/apply", Some(extra_spec)).await;
        let malformed = send(&server, "POST", "/apply", Some(b"not json".to_vec())).await;
        let non_utf8 = send(&server, "POST", "/apply", Some(vec![0xff, 0xfe])).await;
        let unknown_field = send(&server, "POST", "/apply", Some(unknown_key)).await;
        let missing = send(&server, "POST", "/apply", Some(missing_spec)).await;
        let duplicate = send(&server, "POST", "/apply", Some(duplicates)).await;
        let committed = send(&server, "GET", "/apis/muak.dev/v1/tests/atomic", None).await;

        // ASSERT
        assert_eq!(invalid_pair.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(error_reason(&invalid_pair), "Invalid");
        assert_eq!(
            invalid_errors(&invalid_pair),
            vec![
                (String::from("value"), String::from("Zero")),
                (String::from("value"), String::from("MustBePositive")),
            ]
        );
        assert_eq!(atomic.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(committed.status, StatusCode::NOT_FOUND);
        assert_eq!(extra.status, StatusCode::UNPROCESSABLE_ENTITY);
        let extra_value = json_of(&extra);
        assert_eq!(
            extra_value
                .get("details")
                .and_then(|details| details.get("document")),
            Some(&json!("Test first"))
        );
        assert_eq!(
            invalid_errors(&extra),
            vec![(String::from("extra"), String::from("unknown field"))]
        );
        assert_eq!(malformed.status, StatusCode::BAD_REQUEST);
        assert_eq!(error_reason(&malformed), "BadRequest");
        assert_eq!(non_utf8.status, StatusCode::BAD_REQUEST);
        assert_eq!(error_reason(&non_utf8), "BadRequest");
        assert_eq!(unknown_field.status, StatusCode::BAD_REQUEST);
        assert_eq!(error_reason(&unknown_field), "BadRequest");
        assert_eq!(missing.status, StatusCode::BAD_REQUEST);
        assert_eq!(error_reason(&missing), "BadRequest");
        assert_eq!(duplicate.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(error_reason(&duplicate), "Invalid");
        assert_eq!(
            invalid_errors(&duplicate),
            vec![(String::from("name"), String::from("Duplicate"))]
        );
    }

    #[tokio::test]
    async fn list_pages_and_renders_columns() {
        // ARRANGE
        let server = TestServer::start(api());
        let body = apply_body(&[
            document(API_VERSION_STR, "Test", "a", json!({ "value": 7_u64 })),
            document(API_VERSION_STR, "Test", "b", json!({ "value": 2_u64 })),
            document(API_VERSION_STR, "Test", "c", json!({ "value": 3_u64 })),
        ]);
        assert_eq!(
            send(&server, "POST", "/apply", Some(body)).await.status,
            StatusCode::OK
        );
        let status = status_body(1, json!({ "ready": true }));
        assert_eq!(
            send(
                &server,
                "PUT",
                "/apis/muak.dev/v1/tests/a/status",
                Some(status),
            )
            .await
            .status,
            StatusCode::OK
        );

        // ACT
        let first_page = send(
            &server,
            "GET",
            "/apis/muak.dev/v1/tests?limit=2&columns=1",
            None,
        )
        .await;
        let second_page = send(
            &server,
            "GET",
            "/apis/muak.dev/v1/tests?limit=2&continue=b&columns=1",
            None,
        )
        .await;
        let plain = send(&server, "GET", "/apis/muak.dev/v1/tests", None).await;
        let single = send(&server, "GET", "/apis/muak.dev/v1/tests/a?columns=1", None).await;
        let plain_single = send(&server, "GET", "/apis/muak.dev/v1/tests/a", None).await;

        // ASSERT
        assert_eq!(first_page.status, StatusCode::OK);
        let first = json_of(&first_page);
        assert_eq!(item_names(&first), vec!["a", "b"]);
        assert_eq!(first.get("continue"), Some(&json!("b")));
        assert_eq!(first.get("resource_version"), Some(&json!(4_u64)));
        let first_items = first.get("items").and_then(Value::as_array).unwrap();
        assert_eq!(
            first_items[0].get("columns"),
            Some(&json!([
                { "name": "READY", "value": true },
                { "name": "VALUE", "value": 7_u64 },
                { "name": "LABEL", "value": "ready" },
            ]))
        );
        assert_eq!(
            first_items[1].get("columns"),
            Some(&json!([
                { "name": "READY", "value": false },
                { "name": "VALUE", "value": 2_u64 },
                { "name": "LABEL", "value": "pending" },
            ]))
        );
        let second = json_of(&second_page);
        assert_eq!(item_names(&second), vec!["c"]);
        assert!(second.get("continue").is_none());
        let plain_value = json_of(&plain);
        assert!(
            plain_value
                .get("items")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .and_then(|item| item.get("columns"))
                .is_none()
        );
        assert_eq!(
            json_of(&single).get("columns"),
            Some(&json!([
                { "name": "READY", "value": true },
                { "name": "VALUE", "value": 7_u64 },
                { "name": "LABEL", "value": "ready" },
            ]))
        );
        assert!(json_of(&plain_single).get("columns").is_none());
    }

    #[tokio::test]
    async fn list_rejects_invalid_limits() {
        // ARRANGE
        let server = TestServer::start(api());

        // ACT
        let zero = send(&server, "GET", "/apis/muak.dev/v1/tests?limit=0", None).await;
        let over = send(&server, "GET", "/apis/muak.dev/v1/tests?limit=1001", None).await;

        // ASSERT
        assert_bad_request(&zero);
        assert_bad_request(&over);
    }

    #[tokio::test]
    async fn status_route_handles_updates_conflicts_and_errors() {
        // ARRANGE
        let server = TestServer::start(api());
        let apply = apply_body(&[
            document(API_VERSION_STR, "Test", "first", json!({ "value": 1_u64 })),
            document(
                API_VERSION_STR,
                "NoStatus",
                "plain",
                json!({ "value": 1_u64 }),
            ),
        ]);
        assert_eq!(
            send(&server, "POST", "/apply", Some(apply)).await.status,
            StatusCode::OK
        );
        let status = status_body(1, json!({ "ready": true }));
        let path = "/apis/muak.dev/v1/tests/first/status";

        // ACT
        let updated = send(&server, "PUT", path, Some(status.clone())).await;
        let repeated = send(&server, "PUT", path, Some(status)).await;
        let stale = send(
            &server,
            "PUT",
            path,
            Some(status_body(0, json!({ "ready": false }))),
        )
        .await;
        let ahead = send(
            &server,
            "PUT",
            path,
            Some(status_body(5, json!({ "ready": true }))),
        )
        .await;
        let conflict = send(
            &server,
            "PUT",
            "/apis/muak.dev/v1/tests/first/status?uid=99",
            Some(status_body(1, json!({ "ready": true }))),
        )
        .await;
        let no_status = send(
            &server,
            "PUT",
            "/apis/muak.dev/v1/nostatuses/plain/status",
            Some(status_body(1, json!({}))),
        )
        .await;

        // ASSERT
        assert_eq!(updated.status, StatusCode::OK);
        assert_eq!(json_of(&updated), json!({ "resource_version": 3_u64 }));
        assert_eq!(repeated.status, StatusCode::OK);
        assert_eq!(json_of(&repeated), json!({ "resource_version": 3_u64 }));
        assert_eq!(stale.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(error_reason(&stale), "Invalid");
        assert_eq!(
            invalid_errors(&stale),
            vec![(
                String::from("observed_generation"),
                String::from("StaleObservedGeneration")
            )]
        );
        assert_eq!(ahead.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            invalid_errors(&ahead),
            vec![(
                String::from("observed_generation"),
                String::from("AheadOfGeneration")
            )]
        );
        assert_eq!(conflict.status, StatusCode::CONFLICT);
        assert_eq!(error_reason(&conflict), "Conflict");
        assert_eq!(
            json_of(&conflict).get("details").cloned().unwrap(),
            json!({ "uid": 1_u64, "resource_version": 3_u64 })
        );
        assert_eq!(no_status.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            invalid_errors(&no_status),
            vec![(String::from("status"), String::from("NoStatusSubresource"))]
        );
    }

    #[tokio::test]
    async fn status_route_rejects_bad_bodies_and_unknown_status_fields() {
        // ARRANGE
        let server = TestServer::start(api());
        let apply = apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]);
        assert_eq!(
            send(&server, "POST", "/apply", Some(apply)).await.status,
            StatusCode::OK
        );
        let path = "/apis/muak.dev/v1/tests/first/status";

        // ACT
        let malformed = send(&server, "PUT", path, Some(b"not json".to_vec())).await;
        let unknown_key = send(
            &server,
            "PUT",
            path,
            Some(br#"{"observed_generation":1,"status":{"ready":true},"extra":1}"#.to_vec()),
        )
        .await;
        let missing = send(
            &server,
            "PUT",
            path,
            Some(br#"{"status":{"ready":true}}"#.to_vec()),
        )
        .await;
        let unknown_status = send(
            &server,
            "PUT",
            path,
            Some(status_body(1, json!({ "ready": true, "extra": 1_u64 }))),
        )
        .await;

        // ASSERT
        assert_eq!(malformed.status, StatusCode::BAD_REQUEST);
        assert_eq!(error_reason(&malformed), "BadRequest");
        assert_eq!(unknown_key.status, StatusCode::BAD_REQUEST);
        assert_eq!(missing.status, StatusCode::BAD_REQUEST);
        assert_eq!(unknown_status.status, StatusCode::UNPROCESSABLE_ENTITY);
        let value = json_of(&unknown_status);
        assert_eq!(
            value
                .get("details")
                .and_then(|details| details.get("document")),
            Some(&json!("Test first"))
        );
        assert_eq!(
            invalid_errors(&unknown_status),
            vec![(String::from("extra"), String::from("unknown field"))]
        );
    }

    #[tokio::test]
    async fn delete_route_handles_preconditions_and_missing_resources() {
        // ARRANGE
        let server = TestServer::start(api());
        let apply = apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]);
        assert_eq!(
            send(&server, "POST", "/apply", Some(apply)).await.status,
            StatusCode::OK
        );
        let path = "/apis/muak.dev/v1/tests/first";

        // ACT
        let stale_uid = send(&server, "DELETE", &format!("{path}?uid=99"), None).await;
        let stale_version = send(
            &server,
            "DELETE",
            &format!("{path}?resource_version=2"),
            None,
        )
        .await;
        let deleted = send(
            &server,
            "DELETE",
            &format!("{path}?uid=1&resource_version=1"),
            None,
        )
        .await;
        let missing = send(&server, "DELETE", path, None).await;

        // ASSERT
        assert_eq!(stale_uid.status, StatusCode::CONFLICT);
        assert_eq!(error_reason(&stale_uid), "Conflict");
        assert_eq!(
            json_of(&stale_uid).get("details").cloned().unwrap(),
            json!({ "uid": 1_u64, "resource_version": 1_u64 })
        );
        assert_eq!(stale_version.status, StatusCode::CONFLICT);
        assert_eq!(
            json_of(&stale_version).get("details").cloned().unwrap(),
            json!({ "uid": 1_u64, "resource_version": 1_u64 })
        );
        assert_eq!(deleted.status, StatusCode::OK);
        assert_eq!(
            json_of(&deleted),
            json!({ "api_version": "muak.dev/v1", "kind": "Test", "name": "first" })
        );
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
        assert_eq!(error_reason(&missing), "NotFound");
    }

    #[tokio::test]
    async fn body_limit_rejects_large_requests_and_server_recovers() {
        // ARRANGE
        let api = api_with(
            fixed_clock,
            WatchPolicy::default(),
            Limits {
                max_body_bytes: 64,
                max_list_limit: 1000,
            },
        );
        let server = TestServer::start(api);
        let body = apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]);
        assert!(body.len() > 64);

        // ACT
        let too_large = send(&server, "POST", "/apply", Some(body.clone())).await;
        let mut client = Client::connect(&server).await;
        let length = u64::try_from(body.len()).unwrap();
        let declared_response = client
            .request_declared("POST", "/apply", body, length)
            .await;
        let declared = collect_response(declared_response).await;
        let normal = send(&server, "GET", "/apis", None).await;

        // ASSERT
        assert_eq!(too_large.status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(error_reason(&too_large), "RequestTooLarge");
        assert_eq!(declared.status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(error_reason(&declared), "RequestTooLarge");
        assert_eq!(normal.status, StatusCode::OK);
        assert_eq!(
            json_of(&normal)
                .get("kinds")
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            3
        );
    }

    #[tokio::test]
    async fn unknown_paths_wrong_methods_and_query_errors_return_json_envelopes() {
        // ARRANGE
        let server = TestServer::start(api());
        let unknown = send(&server, "GET", "/nope", None).await;
        let wrong_catalog = send(&server, "PUT", "/apis", None).await;
        let wrong_apply = send(&server, "GET", "/apply", None).await;
        let wrong_resource = send(&server, "POST", "/apis/muak.dev/v1/tests/first", None).await;
        let wrong_collection = send(&server, "POST", "/apis/muak.dev/v1/tests", None).await;
        let wrong_status = send(&server, "GET", "/apis/muak.dev/v1/tests/first/status", None).await;
        let finalizer = send(
            &server,
            "PUT",
            "/apis/muak.dev/v1/tests/first/finalizers/guard",
            Some(b"null".to_vec()),
        )
        .await;
        let queries = [
            "/apis/muak.dev/v1/tests?unknown=1",
            "/apis/muak.dev/v1/tests?watch=2",
            "/apis/muak.dev/v1/tests?from=abc",
            "/apis/muak.dev/v1/tests?limit=abc",
            "/apis/muak.dev/v1/tests?columns=2",
            "/apis/muak.dev/v1/tests?limit=1&limit=2",
            "/apis/muak.dev/v1/tests?watch=1&limit=2",
            "/apis/muak.dev/v1/tests?watch=1&columns=1",
            "/apis/muak.dev/v1/tests?from=7",
            "/apis/muak.dev/v1/tests?continue=",
            "/apis/muak.dev/v1/tests/first?watch=1",
            "/apis/muak.dev/v1/tests/first?columns=1&columns=1",
            "/apis/muak.dev/v1/tests/first?uid=abc",
        ];

        // ACT
        let query_responses = send_queries(&server, &queries).await;
        let bad_delete = send(
            &server,
            "DELETE",
            "/apis/muak.dev/v1/tests/first?uid=abc",
            None,
        )
        .await;

        // ASSERT
        assert_eq!(unknown.status, StatusCode::NOT_FOUND);
        assert_eq!(error_reason(&unknown), "NotFound");
        assert_eq!(wrong_catalog.status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(
            json_of(&wrong_catalog),
            json!({ "reason": "BadRequest", "message": "method not allowed" })
        );
        assert_eq!(wrong_apply.status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(wrong_resource.status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(wrong_collection.status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(wrong_status.status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(finalizer.status, StatusCode::NOT_FOUND);
        assert_eq!(error_reason(&finalizer), "NotFound");
        assert_bad_requests(&query_responses);
        assert_bad_request(&bad_delete);
    }
}
