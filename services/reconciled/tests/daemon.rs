//! Daemon socket integration tests.

pub mod common;

#[cfg(test)]
mod tests {
    use hyper::StatusCode;
    use serde_json::json;

    use super::common::{Daemon, send};

    #[tokio::test]
    async fn catalog_lists_no_kinds() {
        // ARRANGE
        let daemon = Daemon::start();

        // ACT
        let response = send(daemon.socket(), "GET", "/apis", None).await;

        // ASSERT
        assert_eq!(response.status, StatusCode::OK);
        assert_eq!(response.content_type.as_deref(), Some("application/json"));
        assert_eq!(response.body.as_ref(), br#"{"kinds":[]}"#);
    }

    #[tokio::test]
    async fn unknown_collection_returns_not_found_envelope() {
        // ARRANGE
        let daemon = Daemon::start();

        // ACT
        let response = send(daemon.socket(), "GET", "/apis/muak.dev/v1/links", None).await;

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
            br#"[{"api_version":"muak.dev/v1","kind":"Link","name":"wan","spec":{}}]"#.to_vec();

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
}
