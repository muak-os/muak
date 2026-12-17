//! Client helper tests over a Unix socket.

pub mod common;

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use reconcile_api_unix::client::Client;
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::common::{API_VERSION_STR, TestServer, api, apply_body, document};

    fn document_body(name: &str, value: u64) -> Vec<u8> {
        apply_body(&[document(
            API_VERSION_STR,
            "Test",
            name,
            json!({ "value": value }),
        )])
    }

    fn parse_line(line: Option<String>) -> Value {
        serde_json::from_str(&line.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn request_gets_json_catalog() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let response = client.request("GET", "/apis", None).await.unwrap();

        // ASSERT
        assert_eq!(response.status, 200);
        assert!(response.is_success());
        assert_eq!(response.content_type.as_deref(), Some("application/json"));
        let catalog = response.json().unwrap();
        assert!(catalog.get("kinds").and_then(Value::as_array).is_some());
    }

    #[tokio::test]
    async fn request_posts_apply_and_preserves_error_envelopes() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = Client::connect(server.path()).await.unwrap();
        let valid = document_body("alpha", 1);
        let invalid = document_body("broken", 0);

        // ACT
        let applied = client
            .request("POST", "/apply", Some(&valid))
            .await
            .unwrap();
        let rejected = client
            .request("POST", "/apply", Some(&invalid))
            .await
            .unwrap();
        let missing = client
            .request("GET", "/apis/muak.dev/v1/tests/missing", None)
            .await
            .unwrap();

        // ASSERT
        assert_eq!(applied.status, 200);
        assert!(applied.is_success());
        assert_eq!(
            applied.json().unwrap().get("resource_version"),
            Some(&json!(1_u64))
        );
        assert_eq!(rejected.status, 422);
        assert!(!rejected.is_success());
        let rejected_value = rejected.json().unwrap();
        assert_eq!(rejected_value.get("reason"), Some(&json!("Invalid")));
        assert_eq!(
            rejected_value
                .get("details")
                .and_then(|details| details.get("errors"))
                .and_then(Value::as_array)
                .map(|errors| {
                    errors
                        .iter()
                        .map(|entry| {
                            (
                                entry
                                    .get("field")
                                    .and_then(Value::as_str)
                                    .unwrap()
                                    .to_owned(),
                                entry
                                    .get("reason")
                                    .and_then(Value::as_str)
                                    .unwrap()
                                    .to_owned(),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            Some(vec![(String::from("value"), String::from("Zero"))])
        );
        assert_eq!(missing.status, 404);
        assert!(!missing.is_success());
        assert_eq!(
            missing.json().unwrap().get("reason"),
            Some(&json!("NotFound"))
        );
    }

    #[tokio::test]
    async fn request_reports_invalid_method() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let error = client
            .request("BAD METHOD", "/apis", None)
            .await
            .err()
            .unwrap();

        // ASSERT
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[tokio::test]
    async fn request_reports_path_without_leading_slash() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let error = client.request("GET", "apis", None).await.err().unwrap();

        // ASSERT
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[tokio::test]
    async fn connect_missing_socket_fails() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("missing.sock");

        // ACT
        let error = Client::connect(&path).await.err().unwrap();

        // ASSERT
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }

    #[tokio::test]
    async fn stream_reads_watch_ndjson_lines() {
        // ARRANGE
        let server = TestServer::start(api());
        let seeded = document_body("watched", 1);
        assert_eq!(
            server.api().apply(&seeded).unwrap().get("resource_version"),
            Some(&json!(1_u64))
        );
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let mut response = client
            .stream("/apis/muak.dev/v1/tests?watch=1&from=0")
            .await
            .unwrap();
        let status = response.status;
        let content_type = response.content_type.take();
        let added = tokio::time::timeout(Duration::from_secs(5), response.lines.next_line())
            .await
            .unwrap()
            .unwrap();
        let updated = document_body("watched", 2);
        assert_eq!(
            server
                .api()
                .apply(&updated)
                .unwrap()
                .get("resource_version"),
            Some(&json!(2_u64))
        );
        let bookmark = tokio::time::timeout(Duration::from_secs(5), response.lines.next_line())
            .await
            .unwrap()
            .unwrap();
        let modified = tokio::time::timeout(Duration::from_secs(5), response.lines.next_line())
            .await
            .unwrap()
            .unwrap();

        // ASSERT
        assert_eq!(status, 200);
        assert_eq!(content_type.as_deref(), Some("application/x-ndjson"));
        let added_value = parse_line(added);
        assert_eq!(added_value.get("type"), Some(&json!("added")));
        assert_eq!(
            added_value
                .get("resource")
                .and_then(|resource| resource.get("name")),
            Some(&json!("watched"))
        );
        assert_eq!(
            added_value
                .get("resource")
                .and_then(|resource| resource.get("spec"))
                .and_then(|spec| spec.get("value")),
            Some(&json!(1_u64))
        );
        let bookmark_value = parse_line(bookmark);
        assert_eq!(bookmark_value.get("type"), Some(&json!("bookmark")));
        assert_eq!(bookmark_value.get("resource_version"), Some(&json!(1_u64)));
        let modified_value = parse_line(modified);
        assert_eq!(modified_value.get("type"), Some(&json!("modified")));
        assert_eq!(
            modified_value
                .get("resource")
                .and_then(|resource| resource.get("spec"))
                .and_then(|spec| spec.get("value")),
            Some(&json!(2_u64))
        );
    }

    #[tokio::test]
    async fn stream_reads_plain_json_body_to_eof() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let mut response = client.stream("/apis").await.unwrap();
        let status = response.status;
        let content_type = response.content_type.take();
        let first = response.lines.next_line().await.unwrap();
        let second = response.lines.next_line().await.unwrap();

        // ASSERT
        assert_eq!(status, 200);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        let body = parse_line(first);
        assert!(body.get("kinds").and_then(Value::as_array).is_some());
        assert!(second.is_none());
    }

    #[tokio::test]
    async fn stream_error_status_keeps_envelope() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = Client::connect(server.path()).await.unwrap();

        // ACT
        let mut response = client
            .stream("/apis/muak.dev/v1/tests?watch=1&from=999")
            .await
            .unwrap();
        let status = response.status;
        let content_type = response.content_type.take();
        let envelope = response.lines.next_line().await.unwrap();
        let done = response.lines.next_line().await.unwrap();

        // ASSERT
        assert_eq!(status, 410);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        let value = parse_line(envelope);
        assert_eq!(value.get("reason"), Some(&json!("Gone")));
        assert!(done.is_none());
    }
}
