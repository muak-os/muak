#[cfg(test)]
mod tests {
    use core::time::Duration;

    use reconcile_api::types::{Limits, WatchPolicy};
    use serde_json::json;

    use crate::common::{LINK_API, TestServer, api_with, apply, link_document, timed};

    #[tokio::test]
    async fn dropping_server_aborts_active_watch_connections() {
        timed(dropping_server_body()).await;
    }

    async fn dropping_server_body() {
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
        let initial = lines.next_line().await.unwrap();
        assert!(initial.is_some());

        // ACT
        server.shutdown().await;
        let next = tokio::time::timeout(Duration::from_secs(1), lines.next_line()).await;

        // ASSERT
        assert!(
            matches!(next, Ok(Ok(None) | Err(_))),
            "watch stream stayed open after server drop"
        );
    }
}
