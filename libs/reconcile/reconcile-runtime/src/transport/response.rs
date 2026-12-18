//! Response success checks, JSON parsing, and API error envelope decoding.

use reconcile_api_unix::client::{LineStream, Response};
use serde_json::Value;

use crate::failure::{ApiCallError, RuntimeError};

pub(super) fn ensure_success(response: Response) -> Result<Response, RuntimeError> {
    if response.is_success() {
        return Ok(response);
    }

    Err(RuntimeError::Api(api_error(
        response.status,
        &response.body,
    )))
}

pub(super) fn parse_json(response: &Response) -> Result<Value, RuntimeError> {
    serde_json::from_slice(&response.body).map_err(RuntimeError::from)
}

pub(super) fn parse_resource_version(response: &Response) -> Result<u64, RuntimeError> {
    let value = parse_json(response)?;
    value
        .get("resource_version")
        .and_then(Value::as_u64)
        .ok_or_else(|| RuntimeError::decode("response missing integer field `resource_version`"))
}

pub(super) async fn read_stream_body(lines: &mut LineStream) -> Result<String, RuntimeError> {
    let mut body = String::new();
    while let Some(line) = lines.next_line().await? {
        body.push_str(&line);
        body.push('\n');
    }

    Ok(body)
}

pub(super) fn api_error(status: u16, body: &[u8]) -> ApiCallError {
    if let Ok(Value::Object(object)) = serde_json::from_slice::<Value>(body) {
        return ApiCallError {
            status,
            reason: object
                .get("reason")
                .and_then(Value::as_str)
                .map(str::to_owned),
            message: object
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_owned),
            details: object.get("details").cloned(),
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

        // ACT
        let error = api_error(503, body);

        // ASSERT
        assert_eq!(error.status, 503);
        assert_eq!(error.reason, None);
        assert_eq!(error.message.as_deref(), Some("gateway unavailable"));
        assert_eq!(error.details, None);
        assert!(!error.is_conflict());
    }
}
