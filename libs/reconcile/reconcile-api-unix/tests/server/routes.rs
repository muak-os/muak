#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::common::{
        LINK_API, LINK_KIND, PLAIN_API, PLAIN_KIND, TestServer, api, apply, apply_body, delete,
        envelope, finalizers_body, get, link_document, plain_document, put, status_body, timed,
    };

    #[tokio::test]
    async fn catalog_route_returns_registry_order() {
        timed(catalog_body()).await;
    }

    async fn catalog_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;

        // ACT
        let response = get(&mut client, "/apis").await;

        // ASSERT
        assert_eq!(response.status, 200);
        assert_eq!(response.content_type.as_deref(), Some("application/json"));
        assert_eq!(
            response.json().unwrap(),
            json!({
                "kinds": [
                    {
                        "api_version": LINK_API,
                        "kind": LINK_KIND,
                        "plural": "links",
                        "singular": "link",
                        "short_names": ["ln"],
                        "status": true,
                        "conditions": true,
                        "cardinality": "many",
                        "print_columns": ["Ready", "Admin", "Mtu", "Type"]
                    },
                    {
                        "api_version": PLAIN_API,
                        "kind": PLAIN_KIND,
                        "plural": "plains",
                        "singular": "plain",
                        "short_names": ["pl"],
                        "status": false,
                        "conditions": false,
                        "cardinality": "many",
                        "print_columns": ["Value"]
                    }
                ]
            })
        );
    }

    #[tokio::test]
    async fn apply_json_creates_resources_and_maps_invalid_documents() {
        timed(apply_json_body()).await;
    }

    async fn apply_json_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;

        // ACT
        let applied = apply(
            &mut client,
            &[
                link_document("alpha", json!({"mtu": 1500_u64})),
                plain_document("plain0"),
            ],
        )
        .await;
        let link = get(
            &mut client,
            &format!("/apis/{LINK_API}/links/alpha?columns=1"),
        )
        .await;
        let plain = get(&mut client, &format!("/apis/{PLAIN_API}/plains/plain0")).await;
        let unknown = apply(
            &mut client,
            &[json!({
                "api_version": LINK_API,
                "kind": "Ghost",
                "name": "ghost0",
                "spec": {}
            })],
        )
        .await;
        let malformed = client
            .request("POST", "/apply", Some(b"not-json"))
            .await
            .unwrap();

        // ASSERT
        assert_eq!(applied.status, 200);
        assert_eq!(
            applied.json().unwrap(),
            json!({
                "created": [
                    {"api_version": LINK_API, "kind": LINK_KIND, "name": "alpha"},
                    {"api_version": PLAIN_API, "kind": PLAIN_KIND, "name": "plain0"}
                ],
                "updated": [],
                "deleted": [],
                "resource_version": 2_u64
            })
        );
        assert_eq!(link.status, 200);
        assert_eq!(
            link.json().unwrap(),
            json!({
                "api_version": LINK_API,
                "kind": LINK_KIND,
                "name": "alpha",
                "uid": 1_u64,
                "generation": 1_u64,
                "resource_version": 1_u64,
                "observed_generation": 0_u64,
                "deletion_timestamp": null,
                "finalizers": [],
                "created_at": 5_u64,
                "updated_at": 5_u64,
                "spec": {"type": "dummy", "up": false, "mtu": 1500_u64},
                "status": {},
                "columns": [
                    {"name": "Ready", "value": null},
                    {"name": "Admin", "value": null},
                    {"name": "Mtu", "value": null},
                    {"name": "Type", "value": "dummy"}
                ]
            })
        );
        assert_eq!(plain.status, 200);
        let plain_body = plain.json().unwrap();
        assert_eq!(plain_body["name"], json!("plain0"));
        assert_eq!(plain_body["spec"], json!({"value": "unset"}));
        assert!(plain_body.get("status").is_none());
        assert_eq!(unknown.status, 422);
        assert_eq!(
            envelope(&unknown),
            json!({
                "reason": "Invalid",
                "message": "kind: UnknownKind",
                "details": {"errors": [{"field": "kind", "reason": "UnknownKind"}]}
            })
        );
        assert_eq!(malformed.status, 400);
        assert_eq!(envelope(&malformed)["reason"], json!("BadRequest"));
    }

    #[tokio::test]
    async fn apply_toml_dispatches_by_content_type_and_maps_errors() {
        timed(apply_toml_body()).await;
    }

    async fn apply_toml_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let valid = "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[link]]\nname = \"toml-a\"\ntype = \"dummy\"\nup = true\nmtu = 1500\n";
        let invalid_spec =
            "api_version = \"network.reconcile.dev/v1alpha1\"\n\n[[link]]\nname = \"bad\"\n";

        // ACT
        let created = client
            .request_with_content_type(
                "POST",
                "/apply",
                Some("application/toml"),
                Some(valid.as_bytes()),
            )
            .await
            .unwrap();
        let fetched = get(&mut client, &format!("/apis/{LINK_API}/links/toml-a")).await;
        let malformed = client
            .request_with_content_type(
                "POST",
                "/apply",
                Some("application/toml"),
                Some(b"api_version = "),
            )
            .await
            .unwrap();
        let invalid = client
            .request_with_content_type(
                "POST",
                "/apply",
                Some("application/toml"),
                Some(invalid_spec.as_bytes()),
            )
            .await
            .unwrap();
        let unsupported = client
            .request_with_content_type("POST", "/apply", Some("text/plain"), Some(b"data"))
            .await
            .unwrap();
        let absent = client
            .request_with_content_type(
                "POST",
                "/apply",
                None,
                Some(&apply_body(&[link_document("absent-a", json!({}))])),
            )
            .await
            .unwrap();

        // ASSERT
        assert_eq!(created.status, 200);
        assert_eq!(
            created.json().unwrap(),
            json!({
                "created": [
                    {"api_version": LINK_API, "kind": LINK_KIND, "name": "toml-a"}
                ],
                "updated": [],
                "deleted": [],
                "resource_version": 1_u64
            })
        );
        assert_eq!(fetched.status, 200);
        assert_eq!(
            fetched.json().unwrap()["spec"],
            json!({"type": "dummy", "up": true, "mtu": 1500_u64})
        );
        assert_eq!(malformed.status, 400);
        assert_eq!(envelope(&malformed)["reason"], json!("BadRequest"));
        assert_eq!(invalid.status, 422);
        let invalid_body = envelope(&invalid);
        assert_eq!(invalid_body["reason"], json!("Invalid"));
        assert_eq!(invalid_body["details"]["document"], json!("Link bad"));
        assert_eq!(
            invalid_body["details"]["errors"],
            json!([{"field": "type", "reason": "missing field"}])
        );
        assert_eq!(unsupported.status, 400);
        assert_eq!(envelope(&unsupported)["reason"], json!("BadRequest"));
        assert_eq!(absent.status, 200);
        assert_eq!(
            absent.json().unwrap()["created"][0]["name"],
            json!("absent-a")
        );
    }

    #[tokio::test]
    async fn list_supports_aliases_paging_continue_and_columns() {
        timed(list_body()).await;
    }

    async fn list_body() {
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

        // ACT
        let first = get(
            &mut client,
            &format!("/apis/{LINK_API}/links?limit=2&columns=1"),
        )
        .await;
        let second = get(
            &mut client,
            &format!("/apis/{LINK_API}/link?limit=2&continue=beta&columns=1"),
        )
        .await;
        let short = get(&mut client, &format!("/apis/{LINK_API}/ln?limit=1")).await;

        // ASSERT
        assert_eq!(first.status, 200);
        let first_body = first.json().unwrap();
        assert_eq!(first_body["resource_version"], json!(3_u64));
        assert_eq!(first_body["continue"], json!("beta"));
        assert_eq!(item_names(&first_body), vec!["alpha", "beta"]);
        assert_eq!(first_body["items"][0]["columns"][0]["name"], json!("Ready"));
        assert_eq!(
            first_body["items"][0]["columns"][3]["value"],
            json!("dummy")
        );
        assert_eq!(second.status, 200);
        let second_body = second.json().unwrap();
        assert_eq!(item_names(&second_body), vec!["gamma"]);
        assert!(second_body.get("continue").is_none());
        assert_eq!(second_body["items"][0]["columns"][0]["value"], Value::Null);
        assert_eq!(short.status, 200);
        let short_body = short.json().unwrap();
        assert_eq!(item_names(&short_body), vec!["alpha"]);
        assert_eq!(short_body["continue"], json!("alpha"));
        assert!(short_body["items"][0].get("columns").is_none());
    }

    #[tokio::test]
    async fn get_supports_columns_and_reports_missing_resources() {
        timed(get_columns_body()).await;
    }

    async fn get_columns_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let applied = apply(&mut client, &[link_document("alpha", json!({}))]).await;
        assert_eq!(applied.status, 200);

        // ACT
        let found = get(
            &mut client,
            &format!("/apis/{LINK_API}/links/alpha?columns=1"),
        )
        .await;
        let missing = get(&mut client, &format!("/apis/{LINK_API}/links/missing")).await;

        // ASSERT
        assert_eq!(found.status, 200);
        assert_eq!(
            found.json().unwrap()["columns"],
            json!([
                {"name": "Ready", "value": null},
                {"name": "Admin", "value": null},
                {"name": "Mtu", "value": null},
                {"name": "Type", "value": "dummy"}
            ])
        );
        assert_eq!(missing.status, 404);
        assert_eq!(
            envelope(&missing),
            json!({"reason": "NotFound", "message": "resource not found"})
        );
    }

    #[tokio::test]
    async fn status_route_updates_status_and_honors_preconditions() {
        timed(status_body_case()).await;
    }

    async fn status_body_case() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let applied = apply(&mut client, &[link_document("alpha", json!({}))]).await;
        assert_eq!(applied.status, 200);
        let body = status_body(1, &json!({"ready": true, "exists": true}));

        // ACT
        let updated = put(
            &mut client,
            &format!("/apis/{LINK_API}/links/alpha/status?uid=1&resource_version=1"),
            &body,
        )
        .await;
        let fetched = get(&mut client, &format!("/apis/{LINK_API}/links/alpha")).await;
        let conflict = put(
            &mut client,
            &format!("/apis/{LINK_API}/links/alpha/status?resource_version=1"),
            &status_body(1, &json!({"ready": false})),
        )
        .await;

        // ASSERT
        assert_eq!(updated.status, 200);
        assert_eq!(updated.json().unwrap(), json!({"resource_version": 2_u64}));
        let fetched_body = fetched.json().unwrap();
        assert_eq!(
            fetched_body["status"],
            json!({"ready": true, "exists": true})
        );
        assert_eq!(fetched_body["observed_generation"], json!(1_u64));
        assert_eq!(fetched_body["resource_version"], json!(2_u64));
        assert_eq!(conflict.status, 409);
        assert_eq!(
            envelope(&conflict),
            json!({
                "reason": "Conflict",
                "message": "conflict with stored resource 1 at version 2",
                "details": {"uid": 1_u64, "resource_version": 2_u64}
            })
        );
    }

    #[tokio::test]
    async fn finalizers_route_updates_and_completes_delete_handshake() {
        timed(finalizers_body_case()).await;
    }

    async fn finalizers_body_case() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let applied = apply(&mut client, &[link_document("alpha", json!({}))]).await;
        assert_eq!(applied.status, 200);

        // ACT
        let added = put(
            &mut client,
            &format!("/apis/{LINK_API}/links/alpha/finalizers?uid=1&resource_version=1"),
            &finalizers_body(&["reconcile.dev/link"]),
        )
        .await;
        let conflict = put(
            &mut client,
            &format!("/apis/{LINK_API}/links/alpha/finalizers?resource_version=1"),
            &finalizers_body(&[]),
        )
        .await;
        let started = delete(
            &mut client,
            &format!("/apis/{LINK_API}/links/alpha?resource_version=2"),
        )
        .await;
        let deleting = get(&mut client, &format!("/apis/{LINK_API}/links/alpha")).await;
        let removed = put(
            &mut client,
            &format!("/apis/{LINK_API}/links/alpha/finalizers?resource_version=3"),
            &finalizers_body(&[]),
        )
        .await;
        let gone = get(&mut client, &format!("/apis/{LINK_API}/links/alpha")).await;

        // ASSERT
        assert_eq!(added.status, 200);
        assert_eq!(
            added.json().unwrap(),
            json!({
                "api_version": LINK_API,
                "kind": LINK_KIND,
                "name": "alpha",
                "resource_version": 2_u64
            })
        );
        assert_eq!(conflict.status, 409);
        assert_eq!(envelope(&conflict)["reason"], json!("Conflict"));
        assert_eq!(started.status, 200);
        assert_eq!(
            started.json().unwrap(),
            json!({"api_version": LINK_API, "kind": LINK_KIND, "name": "alpha"})
        );
        let deleting_body = deleting.json().unwrap();
        assert_eq!(deleting_body["deletion_timestamp"], json!(5_u64));
        assert_eq!(deleting_body["finalizers"], json!(["reconcile.dev/link"]));
        assert_eq!(deleting_body["resource_version"], json!(3_u64));
        assert_eq!(removed.status, 200);
        assert_eq!(
            removed.json().unwrap(),
            json!({
                "api_version": LINK_API,
                "kind": LINK_KIND,
                "name": "alpha",
                "resource_version": 4_u64
            })
        );
        assert_eq!(gone.status, 404);
        assert_eq!(envelope(&gone)["reason"], json!("NotFound"));
    }

    #[tokio::test]
    async fn delete_route_honors_preconditions_and_returns_key() {
        timed(delete_body()).await;
    }

    async fn delete_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let applied = apply(
            &mut client,
            &[link_document("alpha", json!({})), plain_document("plain0")],
        )
        .await;
        assert_eq!(applied.status, 200);

        // ACT
        let conflict = delete(
            &mut client,
            &format!("/apis/{LINK_API}/links/alpha?uid=2&resource_version=1"),
        )
        .await;
        let removed = delete(
            &mut client,
            &format!("/apis/{LINK_API}/links/alpha?uid=1&resource_version=1"),
        )
        .await;
        let missing = get(&mut client, &format!("/apis/{LINK_API}/links/alpha")).await;

        // ASSERT
        assert_eq!(conflict.status, 409);
        assert_eq!(
            envelope(&conflict)["details"],
            json!({"uid": 1_u64, "resource_version": 1_u64})
        );
        assert_eq!(removed.status, 200);
        assert_eq!(
            removed.json().unwrap(),
            json!({"api_version": LINK_API, "kind": LINK_KIND, "name": "alpha"})
        );
        assert_eq!(missing.status, 404);
        assert_eq!(envelope(&missing)["reason"], json!("NotFound"));
    }

    #[tokio::test]
    async fn literal_subresource_names_route_as_resources() {
        timed(literal_names_body()).await;
    }

    async fn literal_names_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let applied = apply(
            &mut client,
            &[
                link_document("status", json!({})),
                link_document("finalizers", json!({})),
            ],
        )
        .await;
        assert_eq!(applied.status, 200);

        // ACT
        let status_resource = get(&mut client, &format!("/apis/{LINK_API}/links/status")).await;
        let finalizers_resource =
            get(&mut client, &format!("/apis/{LINK_API}/links/finalizers")).await;
        let status_updated = put(
            &mut client,
            &format!("/apis/{LINK_API}/links/status/status"),
            &status_body(1, &json!({"ready": true})),
        )
        .await;
        let finalizers_updated = put(
            &mut client,
            &format!("/apis/{LINK_API}/links/finalizers/finalizers"),
            &finalizers_body(&["reconcile.dev/link"]),
        )
        .await;
        let status_deleted = delete(&mut client, &format!("/apis/{LINK_API}/links/status")).await;
        let finalizers_deleted =
            delete(&mut client, &format!("/apis/{LINK_API}/links/finalizers")).await;

        // ASSERT
        assert_eq!(status_resource.status, 200);
        assert_eq!(status_resource.json().unwrap()["name"], json!("status"));
        assert_eq!(finalizers_resource.status, 200);
        assert_eq!(
            finalizers_resource.json().unwrap()["name"],
            json!("finalizers")
        );
        assert_eq!(status_updated.status, 200);
        assert_eq!(
            status_updated.json().unwrap()["resource_version"],
            json!(3_u64)
        );
        assert_eq!(finalizers_updated.status, 200);
        assert_eq!(
            finalizers_updated.json().unwrap()["resource_version"],
            json!(4_u64)
        );
        assert_eq!(status_deleted.status, 200);
        assert_eq!(status_deleted.json().unwrap()["name"], json!("status"));
        assert_eq!(finalizers_deleted.status, 200);
        assert_eq!(
            finalizers_deleted.json().unwrap()["name"],
            json!("finalizers")
        );
    }

    #[tokio::test]
    async fn unknown_paths_and_collections_return_not_found() {
        timed(unknown_paths_body()).await;
    }

    async fn unknown_paths_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let paths = [
            "/apis/network.reconcile.dev/v1alpha1/ghosts",
            "/apis/network.reconcile.dev/v2alpha1/links",
            "/nope",
            "/apis/",
            "/apis/network.reconcile.dev/v1alpha1/links/",
            "/apis/network.reconcile.dev/v1alpha1/links/alpha/status/extra",
        ];

        // ACT
        let mut responses = Vec::new();
        for path in paths {
            responses.push(get(&mut client, path).await);
        }

        // ASSERT
        for response in responses {
            assert_eq!(response.status, 404);
            assert_eq!(response.content_type.as_deref(), Some("application/json"));
            assert_eq!(
                envelope(&response),
                json!({"reason": "NotFound", "message": "resource not found"})
            );
        }
    }

    #[tokio::test]
    async fn wrong_method_on_known_routes_returns_405_envelope() {
        timed(wrong_method_body()).await;
    }

    async fn wrong_method_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let cases = vec![
            ("POST", String::from("/apis"), Some(b"{}".to_vec())),
            ("GET", String::from("/apply"), None),
            (
                "POST",
                format!("/apis/{LINK_API}/links"),
                Some(b"[]".to_vec()),
            ),
            (
                "PUT",
                format!("/apis/{LINK_API}/links/alpha"),
                Some(b"{}".to_vec()),
            ),
            ("GET", format!("/apis/{LINK_API}/links/alpha/status"), None),
            (
                "DELETE",
                format!("/apis/{LINK_API}/links/alpha/finalizers"),
                None,
            ),
        ];

        // ACT
        let mut responses = Vec::new();
        for (method, path, body) in cases {
            responses.push(
                client
                    .request(method, &path, body.as_deref())
                    .await
                    .unwrap(),
            );
        }

        // ASSERT
        for response in responses {
            assert_eq!(response.status, 405);
            assert_eq!(response.content_type.as_deref(), Some("application/json"));
            assert_eq!(
                envelope(&response),
                json!({"reason": "BadRequest", "message": "method not allowed"})
            );
        }
    }

    #[tokio::test]
    async fn percent_encoded_path_slices_are_matched_literally() {
        timed(percent_path_body()).await;
    }

    async fn percent_path_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let applied = apply(&mut client, &[link_document("a%2Fb", json!({}))]).await;
        assert_eq!(applied.status, 200);

        // ACT
        let found = get(&mut client, &format!("/apis/{LINK_API}/links/a%2Fb")).await;
        let wrong_case = get(&mut client, &format!("/apis/{LINK_API}/links/a%2fb")).await;

        // ASSERT
        assert_eq!(found.status, 200);
        assert_eq!(found.json().unwrap()["name"], json!("a%2Fb"));
        assert_eq!(wrong_case.status, 404);
    }

    fn item_names(list: &Value) -> Vec<&str> {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["name"].as_str().unwrap())
            .collect()
    }
}
