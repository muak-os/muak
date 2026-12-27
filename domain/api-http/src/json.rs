//! JSON request and response helpers.

use api::error::ApiError;
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::{Request, Response, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Body, MAX_JSON_BODY, error, upload};

/// Reads and decodes a JSON request body.
///
/// # Errors
///
/// Returns `UnsupportedMediaType` when the content type is not
/// `application/json`, `RequestTooLarge` when the body exceeds
/// [`MAX_JSON_BODY`], and `InvalidRequest` for body read or decoding failures.
pub(crate) async fn read<T: DeserializeOwned>(req: Request<Incoming>) -> Result<T, ApiError> {
    if !has_json_content_type(&req) {
        return Err(ApiError::unsupported_media_type(
            "expected application/json",
        ));
    }

    parse(req.into_body()).await
}

/// Builds a JSON response with the given status code.
///
/// # Errors
///
/// Returns an internal error when the body cannot be serialized.
pub(crate) fn response<T: Serialize>(
    status: StatusCode,
    body: &T,
) -> Result<Response<Body>, ApiError> {
    let bytes = serde_json::to_vec(body).map_err(|error| {
        ApiError::internal(format!("failed to serialize JSON response: {error}"))
    })?;
    let mut response = Response::new(Body::Full(Bytes::from(bytes)));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

    Ok(response)
}

/// Builds a response with an empty body and no content type.
#[must_use = "the response must be sent to the caller"]
pub(crate) fn empty_response(status: StatusCode) -> Response<Body> {
    let mut response = Response::new(Body::Empty);
    *response.status_mut() = status;

    response
}

/// Builds a `204 No Content` response without a body or content type.
#[must_use = "the response must be sent to the caller"]
pub(crate) fn no_content() -> Response<Body> {
    empty_response(StatusCode::NO_CONTENT)
}

/// Decodes a successful JSON response or a bounded JSON error response.
///
/// # Errors
///
/// Returns the decoded HTTP error for non-success statuses, or a decoding or
/// body error for invalid successful responses.
pub(crate) async fn expect<T: DeserializeOwned>(resp: Response<Incoming>) -> Result<T, ApiError> {
    if resp.status().is_success() {
        parse(resp.into_body()).await
    } else {
        Err(error::from_response(resp).await)
    }
}

/// Accepts any successful response or decodes the HTTP error response.
///
/// # Errors
///
/// Returns the decoded HTTP error for non-success statuses.
pub(crate) async fn expect_empty(resp: Response<Incoming>) -> Result<(), ApiError> {
    if resp.status().is_success() {
        Ok(())
    } else {
        Err(error::from_response(resp).await)
    }
}

async fn parse<T: DeserializeOwned>(body: Incoming) -> Result<T, ApiError> {
    let limit = u64::try_from(MAX_JSON_BODY).unwrap_or(u64::MAX);
    let bytes = upload::read_body(body, limit).await?;

    serde_json::from_slice(&bytes)
        .map_err(|error| ApiError::invalid_request(format!("invalid JSON body: {error}")))
}

fn has_json_content_type(req: &Request<Incoming>) -> bool {
    req.headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(is_json_media_type)
}

fn is_json_media_type(value: &str) -> bool {
    value
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("application/json")
}

#[cfg(test)]
mod tests {
    use api::error::Code;
    use http_body_util::BodyExt as _;
    use serde::Serializer;
    use serde::ser::Error;

    use super::*;

    struct Failing;

    impl Serialize for Failing {
        fn serialize<S>(&self, _serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            Err(Error::custom("boom"))
        }
    }

    #[tokio::test]
    async fn response_sets_status_content_type_and_json_body() {
        // ARRANGE
        let payload = serde_json::json!({"value": 42_i32});

        // ACT
        let response = response(StatusCode::CREATED, &payload).unwrap();
        let status = response.status();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = response.into_body().collect().await.unwrap().to_bytes();

        // ASSERT
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(body.as_ref(), br#"{"value":42}"#);
    }

    #[test]
    fn response_serialization_failure_is_internal() {
        // ARRANGE
        let payload = Failing;

        // ACT
        let result = response(StatusCode::OK, &payload);
        let Err(error) = result else {
            panic!("serialization should fail");
        };

        // ASSERT
        assert_eq!(error.code(), Code::Internal);
        assert!(error.message().contains("boom"));
    }

    #[test]
    fn empty_response_and_no_content_are_empty_without_content_type() {
        // ARRANGE
        let status = StatusCode::ACCEPTED;

        // ACT
        let response = empty_response(status);
        let no_content = no_content();

        // ASSERT
        assert_eq!(response.status(), status);
        assert!(response.headers().get(CONTENT_TYPE).is_none());
        assert!(matches!(response.into_body(), Body::Empty));
        assert_eq!(no_content.status(), StatusCode::NO_CONTENT);
        assert!(no_content.headers().get(CONTENT_TYPE).is_none());
        assert!(matches!(no_content.into_body(), Body::Empty));
    }

    #[test]
    fn json_media_type_accepts_parameters_and_rejects_other_types() {
        // ARRANGE
        let accepted = [
            "application/json",
            "application/json; charset=utf-8",
            "Application/JSON; x=y",
        ];
        let rejected = ["", "text/plain", "application/x-ndjson"];

        // ACT
        let accepted_results = accepted.map(is_json_media_type);
        let rejected_results = rejected.map(is_json_media_type);

        // ASSERT
        assert!(accepted_results.into_iter().all(|value| value));
        assert!(rejected_results.into_iter().all(|value| !value));
    }
}
