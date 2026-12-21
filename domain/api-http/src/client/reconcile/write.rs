//! Reconcile status and finalizer write request builders.

use api::error::ApiError;
use api::route::Method;
use hyper::Request;
use hyper::body::Bytes;
use serde_json::{Value, json};

use super::{Body, Pins, Target, literal};
use crate::client::build;

const JSON_MEDIA_TYPE: &str = "application/json";

pub(super) fn status_request(
    target: Target<'_>,
    pins: Pins,
    observed_generation: u64,
    status: &Value,
) -> Result<Request<Body>, ApiError> {
    let path = literal::status(target)?;
    let path = literal::pins(&path, pins);
    let payload = json!({
        "observed_generation": observed_generation,
        "status": status,
    });

    json_put(&path, &payload)
}

pub(super) fn finalizers_request(
    target: Target<'_>,
    pins: Pins,
    finalizers: &[String],
) -> Result<Request<Body>, ApiError> {
    let path = literal::finalizers(target)?;
    let path = literal::pins(&path, pins);
    let payload = json!({ "finalizers": finalizers });

    json_put(&path, &payload)
}

fn json_put(path: &str, payload: &Value) -> Result<Request<Body>, ApiError> {
    let bytes = serde_json::to_vec(payload).map_err(|error| {
        ApiError::internal(format!("failed to serialize reconcile request: {error}"))
    })?;

    build(
        Method::Put,
        path,
        Some(JSON_MEDIA_TYPE),
        Body::Full(Bytes::from(bytes)),
    )
}

#[cfg(test)]
mod tests {
    use api::error::Code;
    use http_body_util::BodyExt as _;
    use serde_json::json;

    use super::{finalizers_request, status_request};
    use crate::client::reconcile::{Pins, Target};

    const API_VERSION: &str = "network.muak.dev/v1alpha1";
    const COLLECTION: &str = "links";

    const fn target(name: &str) -> Target<'_> {
        Target {
            api_version: API_VERSION,
            collection: COLLECTION,
            name,
        }
    }

    const fn pins() -> Pins {
        Pins {
            uid: 3,
            resource_version: 7,
        }
    }

    #[tokio::test]
    async fn status_request_puts_pinned_json_body() {
        // ARRANGE
        let status = json!({"ready": true});

        // ACT
        let request = status_request(target("link0"), pins(), 4, &status).expect("status request");
        let method = request.method().clone();
        let uri = request.uri().to_string();
        let content_type = request
            .headers()
            .get(hyper::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = request.into_body().collect().await.unwrap().to_bytes();

        // ASSERT
        assert_eq!(method, hyper::Method::PUT);
        assert_eq!(
            uri,
            "/apis/network.muak.dev/v1alpha1/links/link0/status?uid=3&resource_version=7"
        );
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(
            body.as_ref(),
            br#"{"observed_generation":4,"status":{"ready":true}}"#
        );
    }

    #[tokio::test]
    async fn finalizers_request_puts_pinned_json_body() {
        // ARRANGE
        let finalizers = [String::from("example.test/hold")];

        // ACT
        let request =
            finalizers_request(target("link0"), pins(), &finalizers).expect("finalizers request");
        let method = request.method().clone();
        let uri = request.uri().to_string();
        let content_type = request
            .headers()
            .get(hyper::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = request.into_body().collect().await.unwrap().to_bytes();

        // ASSERT
        assert_eq!(method, hyper::Method::PUT);
        assert_eq!(
            uri,
            "/apis/network.muak.dev/v1alpha1/links/link0/finalizers?uid=3&resource_version=7"
        );
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(body.as_ref(), br#"{"finalizers":["example.test/hold"]}"#);
    }

    #[test]
    fn write_requests_reject_unsafe_names() {
        // ARRANGE
        let status = json!({});
        let finalizers = Vec::new();

        // ACT
        let status_error = status_request(target("bad name"), pins(), 4, &status)
            .err()
            .expect("unsafe status name");
        let finalizers_error = finalizers_request(target("bad name"), pins(), &finalizers)
            .err()
            .expect("unsafe finalizers name");

        // ASSERT
        assert_eq!(status_error.code(), Code::InvalidRequest);
        assert_eq!(finalizers_error.code(), Code::InvalidRequest);
    }
}
