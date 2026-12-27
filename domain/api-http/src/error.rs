//! API error response encoding and client error decoding.

use api::error::{ApiError, Code};
use http_body_util::BodyExt as _;
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::{Response, StatusCode};

use crate::body::Body;
use crate::{MAX_ERROR_BODY, json};

/// Builds a JSON error response with the status assigned to the error code.
#[must_use = "the error response must be sent to the caller"]
pub(crate) fn response(error: &ApiError) -> Response<Body> {
    let status = StatusCode::from_u16(error.code().http_status())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);

    match json::response(status, error) {
        Ok(response) => response,
        Err(_) => fallback_response(),
    }
}

/// Decodes a non-success HTTP response into an API error.
pub(crate) async fn from_response(response: Response<Incoming>) -> ApiError {
    let status = response.status();
    let bytes = read_bounded(response.into_body(), MAX_ERROR_BODY).await;

    decode(status, &bytes)
}

fn fallback_response() -> Response<Body> {
    let mut response = Response::new(Body::Full(Bytes::from_static(
        br#"{"code":"internal","message":"failed to serialize error response"}"#,
    )));
    *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

    response
}

async fn read_bounded(mut body: Incoming, limit: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    while bytes.len() < limit {
        let Some(frame) = body.frame().await else {
            break;
        };
        let Ok(frame) = frame else {
            break;
        };
        let Ok(data) = frame.into_data() else {
            continue;
        };
        let remaining = limit.saturating_sub(bytes.len());
        bytes.extend(data.iter().take(remaining).copied());
    }

    bytes
}

fn decode(status: StatusCode, bytes: &[u8]) -> ApiError {
    if let Ok(error) = serde_json::from_slice::<ApiError>(bytes) {
        return error;
    }
    let code = Code::from_http_status(status.as_u16());
    let message = match status.canonical_reason() {
        Some(reason) => reason.to_owned(),
        None => format!("HTTP {}", status.as_u16()),
    };

    ApiError::new(code, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn response_has_exact_json_status_and_content_type() {
        // ARRANGE
        let error = ApiError::new(Code::NotFound, "missing");

        // ACT
        let response = response(&error);
        let status = response.status();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = response.into_body().collect().await.unwrap().to_bytes();

        // ASSERT
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(
            body.as_ref(),
            br#"{"code":"not_found","message":"missing"}"#
        );
    }

    #[test]
    fn decode_returns_valid_json_error() {
        // ARRANGE
        let bytes = br#"{"code":"permission_denied","message":"no access"}"#;

        // ACT
        let error = decode(StatusCode::FORBIDDEN, bytes);

        // ASSERT
        assert_eq!(error.code(), Code::PermissionDenied);
        assert_eq!(error.message(), "no access");
    }

    #[test]
    fn decode_malformed_body_falls_back_to_status() {
        // ARRANGE
        let bytes = b"not json";

        // ACT
        let error = decode(StatusCode::SERVICE_UNAVAILABLE, bytes);

        // ASSERT
        assert_eq!(error.code(), Code::Unavailable);
        assert_eq!(error.message(), "Service Unavailable");
    }

    #[test]
    fn decode_truncated_json_falls_back_to_status() {
        // ARRANGE
        let bytes = br#"{"code":"invalid_request","message":"cut"#;

        // ACT
        let error = decode(StatusCode::BAD_REQUEST, bytes);

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
        assert_eq!(error.message(), "Bad Request");
    }
}
