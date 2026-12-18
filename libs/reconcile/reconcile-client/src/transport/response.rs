//! Response success checks, JSON parsing, and API error envelope decoding.

use reconcile_api_unix::client::{LineStream, Response};
use serde_json::Value;

use crate::failure::{ApiCallError, ClientError};

#[derive(serde::Deserialize)]
struct ErrorEnvelope {
    reason: Option<String>,
    message: Option<String>,
    details: Option<Value>,
}

/// Returns the response when successful or an API error otherwise.
pub(super) fn ensure_success(response: Response) -> Result<Response, ClientError> {
    if response.is_success() {
        return Ok(response);
    }

    Err(ClientError::Api(api_error(response.status, &response.body)))
}

/// Parses a JSON response body.
pub(super) fn parse_json(response: &Response) -> Result<Value, ClientError> {
    serde_json::from_slice(&response.body).map_err(ClientError::from)
}

/// Parses the resource version field of a JSON response.
pub(super) fn parse_resource_version(response: &Response) -> Result<u64, ClientError> {
    let value = parse_json(response)?;
    value
        .get("resource_version")
        .and_then(Value::as_u64)
        .ok_or_else(|| ClientError::decode("response missing integer field `resource_version`"))
}

/// Collects all remaining stream lines into one body string.
pub(super) async fn read_stream_body(lines: &mut LineStream) -> Result<String, ClientError> {
    let mut body = String::new();
    while let Some(line) = lines.next_line().await? {
        body.push_str(&line);
        body.push('\n');
    }

    Ok(body)
}

/// Parses an API error envelope from a response body.
pub(super) fn api_error(status: u16, body: &[u8]) -> ApiCallError {
    if let Ok(envelope) = serde_json::from_slice::<ErrorEnvelope>(body)
        && (envelope.reason.is_some() || envelope.message.is_some() || envelope.details.is_some())
    {
        return ApiCallError {
            status,
            reason: envelope.reason,
            message: envelope.message,
            details: envelope.details,
        };
    }
    let message = String::from_utf8_lossy(body).into_owned();
    let message = if message.is_empty() {
        None
    } else {
        Some(message)
    };

    ApiCallError {
        status,
        reason: None,
        message,
        details: None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::api_error;

    #[test]
    fn parses_error_envelope_fields_and_details() {
        // ARRANGE
        let body = json!({
            "reason": "Conflict",
            "message": "stale version",
            "details": {"uid": 4_u64, "resource_version": 9_u64}
        })
        .to_string();

        // ACT
        let error = api_error(409, body.as_bytes());

        // ASSERT
        assert_eq!(error.status, 409);
        assert_eq!(error.reason.as_deref(), Some("Conflict"));
        assert_eq!(error.message.as_deref(), Some("stale version"));
        assert_eq!(
            error.details,
            Some(json!({"uid": 4_u64, "resource_version": 9_u64}))
        );
        assert!(error.is_conflict());
    }

    #[test]
    fn falls_back_to_raw_body_for_non_envelope_errors() {
        // ARRANGE
        let body = b"gateway unavailable";
        let malformed = br#"{"reason":1,"message":null}"#;
        let empty_object = b"{}";

        // ACT
        let error = api_error(503, body);
        let malformed_error = api_error(400, malformed);
        let empty_error = api_error(500, empty_object);

        // ASSERT
        assert_eq!(error.status, 503);
        assert_eq!(error.reason, None);
        assert_eq!(error.message.as_deref(), Some("gateway unavailable"));
        assert_eq!(error.details, None);
        assert!(!error.is_conflict());
        assert_eq!(
            malformed_error.message.as_deref(),
            Some("{\"reason\":1,\"message\":null}")
        );
        assert_eq!(empty_error.message.as_deref(), Some("{}"));
    }
}
