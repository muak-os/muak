//! Daemon socket integration tests.

pub mod common;

#[cfg(test)]
mod tests {
    use hyper::StatusCode;
    use serde_json::{Value, json};

    use super::common::{Daemon, HttpResponse, send};

    fn json_of(response: &HttpResponse) -> Value {
        assert_eq!(response.content_type.as_deref(), Some("application/json"));

        response.json()
    }

    fn link_apply_body(spec: &Value) -> Vec<u8> {
        json!([{
            "api_version": "muak.dev/v1",
            "kind": "Link",
            "name": "muak-dummy0",
            "spec": spec,
        }])
        .to_string()
        .into_bytes()
    }

    #[tokio::test]
    async fn catalog_lists_link_kind() {
        // ARRANGE
        let daemon = Daemon::start();

        // ACT
        let response = send(daemon.socket(), "GET", "/apis", None).await;

        // ASSERT
        assert_eq!(response.status, StatusCode::OK);
        assert_eq!(response.content_type.as_deref(), Some("application/json"));
        assert_eq!(
            response.body.as_ref(),
            br#"{"kinds":[{"api_version":"muak.dev/v1","deprecated":false,"kind":"Link","plural":"links","print_columns":["Ready","Admin"],"short_names":["ln"],"singular":"link","status":true}]}"#
        );
    }

    #[tokio::test]
    async fn unknown_collection_returns_not_found_envelope() {
        // ARRANGE
        let daemon = Daemon::start();

        // ACT
        let response = send(daemon.socket(), "GET", "/apis/muak.dev/v1/widgets", None).await;

        // ASSERT
        assert_eq!(response.status, StatusCode::NOT_FOUND);
        assert_eq!(
            response.json(),
            json!({
                "reason": "NotFound",
                "message": "resource not found",
            })
        );
    }

    #[tokio::test]
    async fn apply_with_unknown_kind_returns_invalid_envelope() {
        // ARRANGE
        let daemon = Daemon::start();
        let body =
            br#"[{"api_version":"muak.dev/v1","kind":"Widget","name":"wan","spec":{}}]"#.to_vec();

        // ACT
        let response = send(daemon.socket(), "POST", "/apply", Some(body)).await;

        // ASSERT
        assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            response.json(),
            json!({
                "reason": "Invalid",
                "message": "kind: UnknownKind",
                "details": {
                    "errors": [{ "field": "kind", "reason": "UnknownKind" }],
                },
            })
        );
    }

    #[tokio::test]
    async fn apply_link_returns_created_resource_through_catalog_list_and_get() {
        // ARRANGE
        let daemon = Daemon::start();
        let body = link_apply_body(&json!({"type": "dummy", "up": true, "mtu": 1500_u32}));

        // ACT
        let applied = send(daemon.socket(), "POST", "/apply", Some(body)).await;
        let catalog = send(daemon.socket(), "GET", "/apis", None).await;
        let listed = send(daemon.socket(), "GET", "/apis/muak.dev/v1/links", None).await;
        let fetched = send(
            daemon.socket(),
            "GET",
            "/apis/muak.dev/v1/links/muak-dummy0",
            None,
        )
        .await;

        // ASSERT
        assert_eq!(applied.status, StatusCode::OK);
        assert_eq!(
            json_of(&applied),
            json!({
                "created": [{
                    "api_version": "muak.dev/v1",
                    "kind": "Link",
                    "name": "muak-dummy0",
                }],
                "updated": [],
                "deleted": [],
                "resource_version": 1_u64,
            })
        );
        let kinds = json_of(&catalog).get("kinds").cloned().unwrap();
        assert_eq!(
            kinds,
            json!([{
                "api_version": "muak.dev/v1",
                "kind": "Link",
                "plural": "links",
                "singular": "link",
                "short_names": ["ln"],
                "status": true,
                "deprecated": false,
                "print_columns": ["Ready", "Admin"],
            }])
        );
        let expected = json!({
            "api_version": "muak.dev/v1",
            "kind": "Link",
            "name": "muak-dummy0",
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 1_u64,
            "observed_generation": 0_u64,
            "deletion_timestamp": null,
            "finalizers": [],
            "owner_refs": [],
            "created_at": 7_u64,
            "updated_at": 7_u64,
            "spec": { "type": "dummy", "up": true, "mtu": 1500_u32 },
            "status": { "ready": false, "admin": false, "conditions": [] },
        });
        assert_eq!(json_of(&fetched), expected);
        assert_eq!(
            json_of(&listed),
            json!({ "items": [expected], "resource_version": 1_u64 })
        );
    }

    #[tokio::test]
    async fn apply_link_with_invalid_mtu_returns_codec_validation_errors() {
        // ARRANGE
        let daemon = Daemon::start();
        let body = link_apply_body(&json!({"type": "dummy", "up": true, "mtu": 100_u32}));

        // ACT
        let response = send(daemon.socket(), "POST", "/apply", Some(body)).await;

        // ASSERT
        assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            response.json(),
            json!({
                "reason": "Invalid",
                "message": "Link muak-dummy0: mtu: OutOfRange",
                "details": {
                    "document": "Link muak-dummy0",
                    "errors": [{ "field": "mtu", "reason": "OutOfRange" }],
                },
            })
        );
    }

    #[tokio::test]
    async fn startup_resources_toml_serves_link_through_list() {
        // ARRANGE
        let daemon = Daemon::start_with(
            "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"muak-dummy0\"\ntype = \"dummy\"\nup = true\nmtu = 1500\n",
        );

        // ACT
        let response = send(daemon.socket(), "GET", "/apis/muak.dev/v1/links", None).await;

        // ASSERT
        assert_eq!(response.status, StatusCode::OK);
        let listed = json_of(&response);
        let items = listed.get("items").and_then(Value::as_array).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].get("name"), Some(&json!("muak-dummy0")));
        assert_eq!(
            items[0].get("spec"),
            Some(&json!({ "type": "dummy", "up": true, "mtu": 1500_u32 }))
        );
    }
}
