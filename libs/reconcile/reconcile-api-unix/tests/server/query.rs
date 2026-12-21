#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::common::{
        LINK_API, TestServer, api, apply, apply_body, delete, envelope, link_document, put,
        status_body, timed,
    };

    #[tokio::test]
    async fn collection_query_rejects_invalid_duplicate_and_mixed_parameters() {
        timed(collection_query_body()).await;
    }

    async fn collection_query_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let cases = [
            "limit=abc",
            "limit=-1",
            "limit=+1",
            "limit=0",
            "columns=2",
            "columns=0",
            "columns=1&columns=1",
            "unknown=1",
            "from=1",
            "watch=0",
            "watch=true",
            "watch=1&limit=1",
            "watch=1&columns=1",
            "watch=1&continue=alpha",
            "watch=1&from=x",
            "watch=1&watch=1",
            "limit",
            "&limit=1",
        ];

        // ACT
        let mut responses = Vec::new();
        for query in cases {
            let path = format!("/apis/{LINK_API}/links?{query}");
            responses.push(client.request("GET", &path, None).await.unwrap());
        }

        // ASSERT
        for (response, query) in responses.iter().zip(cases) {
            assert_eq!(response.status, 400, "query {query}");
            assert_eq!(response.content_type.as_deref(), Some("application/json"));
            assert_eq!(envelope(response)["reason"], json!("BadRequest"));
        }
    }

    #[tokio::test]
    async fn get_and_write_queries_reject_unknown_and_invalid_parameters() {
        timed(get_and_write_query_body()).await;
    }

    async fn get_and_write_query_body() {
        // ARRANGE
        let server = TestServer::start(api());
        let mut client = server.client().await;
        let applied = apply(&mut client, &[link_document("alpha", json!({}))]).await;
        assert_eq!(applied.status, 200);
        let status_path = format!("/apis/{LINK_API}/links/alpha/status");
        let resource_path = format!("/apis/{LINK_API}/links/alpha");
        let body = status_body(1, &json!({"ready": true}));

        // ACT
        let get_cases = [
            get_query(&mut client, &resource_path, "columns=2").await,
            get_query(&mut client, &resource_path, "limit=1").await,
            get_query(&mut client, &resource_path, "columns=1&columns=1").await,
            get_query(&mut client, &resource_path, "columns=").await,
            put(&mut client, &format!("{status_path}?uid=abc"), &body).await,
            put(
                &mut client,
                &format!("{status_path}?resource_version=abc"),
                &body,
            )
            .await,
            put(&mut client, &format!("{status_path}?uid=1&uid=2"), &body).await,
            put(&mut client, &format!("{status_path}?other=1"), &body).await,
            delete(&mut client, &format!("{resource_path}?resource_version=x")).await,
            delete(&mut client, &format!("{resource_path}?columns=1")).await,
            client.request("GET", "/apis?x=1", None).await.unwrap(),
            client
                .request_with_content_type(
                    "POST",
                    "/apply?x=1",
                    Some("application/toml"),
                    Some(&apply_body(&[link_document("alpha", json!({}))])),
                )
                .await
                .unwrap(),
        ];

        // ASSERT
        for response in get_cases {
            assert_eq!(response.status, 400);
            assert_eq!(envelope(&response)["reason"], json!("BadRequest"));
        }
    }

    async fn get_query(
        client: &mut reconcile_client_unix::raw::Client,
        path: &str,
        query: &str,
    ) -> reconcile_client_unix::raw::Response {
        client
            .request("GET", &format!("{path}?{query}"), None)
            .await
            .unwrap()
    }
}
