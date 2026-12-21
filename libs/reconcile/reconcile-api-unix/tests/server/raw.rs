#[cfg(test)]
mod tests {
    use hyper::header::{CONTENT_TYPE, HeaderValue};
    use reconcile_api::types::{Limits, WatchPolicy};
    use serde_json::json;

    use crate::common::{
        LINK_API, TestServer, api, api_with, apply_body, envelope, get, link_document, raw_request,
        timed,
    };

    const SMALL_LIMIT: usize = 64;

    #[tokio::test]
    async fn declared_content_length_over_limit_returns_413_without_processing() {
        timed(declared_over_limit_body()).await;
    }

    async fn declared_over_limit_body() {
        // ARRANGE
        let limits = Limits {
            max_body_bytes: SMALL_LIMIT,
            ..Limits::default()
        };
        let body = apply_body(&[link_document("oversize", json!({"mtu": 1500_u64}))]);
        assert!(body.len() > SMALL_LIMIT);
        let server = TestServer::start(api_with(WatchPolicy::default(), limits));
        let mut client = server.client().await;

        // ACT
        let response = client
            .request_with_content_type("POST", "/apply", Some("application/toml"), Some(&body))
            .await
            .unwrap();
        let missing = get(&mut client, &format!("/apis/{LINK_API}/links/oversize")).await;

        // ASSERT
        assert_eq!(response.status, 413);
        assert_eq!(response.content_type.as_deref(), Some("application/json"));
        assert_eq!(
            envelope(&response),
            json!({
                "reason": "RequestTooLarge",
                "message": "request body too large"
            })
        );
        assert_eq!(missing.status, 404);
    }

    #[tokio::test]
    async fn streamed_body_without_content_length_over_limit_returns_413() {
        timed(streamed_over_limit_body()).await;
    }

    async fn streamed_over_limit_body() {
        // ARRANGE
        let limits = Limits {
            max_body_bytes: SMALL_LIMIT,
            ..Limits::default()
        };
        let body = apply_body(&[link_document("streamed", json!({"mtu": 1500_u64}))]);
        let chunks = body
            .chunks(32)
            .map(<[u8]>::to_vec)
            .collect::<Vec<Vec<u8>>>();
        assert!(chunks.len() > 1);
        let server = TestServer::start(api_with(WatchPolicy::default(), limits));
        let mut client = server.client().await;

        // ACT
        let response = raw_request(
            server.path(),
            "POST",
            "/apply",
            vec![("content-type", HeaderValue::from_static("application/toml"))],
            chunks,
        )
        .await;
        let missing = get(&mut client, &format!("/apis/{LINK_API}/links/streamed")).await;

        // ASSERT
        assert_eq!(response.status, 413);
        assert_eq!(response.content_type.as_deref(), Some("application/json"));
        assert_eq!(
            response.json(),
            json!({
                "reason": "RequestTooLarge",
                "message": "request body too large"
            })
        );
        assert_eq!(missing.status, 404);
    }

    #[tokio::test]
    async fn bodyless_routes_ignore_request_bodies_and_length_limits() {
        timed(bodyless_body()).await;
    }

    async fn bodyless_body() {
        // ARRANGE
        let limits = Limits {
            max_body_bytes: SMALL_LIMIT,
            ..Limits::default()
        };
        let server = TestServer::start(api_with(WatchPolicy::default(), limits));
        let payload = vec![b'x'; SMALL_LIMIT * 2];
        let length = HeaderValue::from_str(&payload.len().to_string()).unwrap();
        let headers = vec![("content-length", length)];

        // ACT
        let catalog = raw_request(
            server.path(),
            "GET",
            "/apis",
            headers.clone(),
            vec![payload.clone()],
        )
        .await;
        let list = raw_request(
            server.path(),
            "GET",
            &format!("/apis/{LINK_API}/links"),
            headers,
            vec![payload],
        )
        .await;

        // ASSERT
        assert_eq!(catalog.status, 200);
        assert_eq!(catalog.content_type.as_deref(), Some("application/json"));
        assert_eq!(catalog.json()["kinds"].as_array().unwrap().len(), 2);
        assert_eq!(list.status, 200);
        assert_eq!(list.json()["items"], json!([]));
    }

    #[tokio::test]
    async fn invalid_content_type_header_bytes_return_bad_request() {
        timed(invalid_content_type_body()).await;
    }

    async fn invalid_content_type_body() {
        // ARRANGE
        let server = TestServer::start(api());

        // ACT
        let response = raw_request(
            server.path(),
            "POST",
            "/apply",
            vec![(
                CONTENT_TYPE.as_str(),
                HeaderValue::from_bytes(b"application/\xff").unwrap(),
            )],
            vec![b"api_version = \"network.reconcile.dev/v1alpha1\"\n".to_vec()],
        )
        .await;

        // ASSERT
        assert_eq!(response.status, 400);
        assert_eq!(
            response.json(),
            json!({
                "reason": "BadRequest",
                "message": "invalid content-type header"
            })
        );
    }
}
