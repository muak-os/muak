//! Decoding of reconcile JSON error envelopes into API errors.

use api::error::{ApiError, Code};
use hyper::Response;
use hyper::body::Incoming;
use serde::Deserialize;
use serde_json::Value;

use crate::{MAX_ERROR_BODY, upload};

#[derive(Deserialize)]
struct ErrorEnvelope {
    reason: Option<String>,
    message: Option<String>,
    details: Option<Value>,
}

/// Reads a non-success response and decodes its reconcile error envelope.
pub(super) async fn decode_response(response: Response<Incoming>) -> ApiError {
    let status = response.status().as_u16();
    let limit = u64::try_from(MAX_ERROR_BODY).unwrap_or(u64::MAX);
    let bytes = upload::read_body(response.into_body(), limit)
        .await
        .unwrap_or_default();

    decode_body(status, &bytes)
}

/// Decodes a reconcile error body for an HTTP status.
pub(super) fn decode_body(status: u16, body: &[u8]) -> ApiError {
    let (reason, message, details) = match serde_json::from_slice::<ErrorEnvelope>(body) {
        Ok(envelope)
            if envelope.reason.is_some()
                || envelope.message.is_some()
                || envelope.details.is_some() =>
        {
            (envelope.reason, envelope.message, envelope.details)
        }
        _ => {
            let raw = String::from_utf8_lossy(body).into_owned();
            let message = (!raw.is_empty()).then_some(raw);

            (None, message, None)
        }
    };
    let rendered = format_message(
        status,
        reason.as_deref(),
        message.as_deref(),
        details.as_ref(),
    );

    ApiError::new(code_for(status), rendered)
}

const fn code_for(status: u16) -> Code {
    match status {
        400 | 410 | 422 => Code::InvalidRequest,
        403 => Code::PermissionDenied,
        404 => Code::NotFound,
        409 => Code::Conflict,
        413 => Code::RequestTooLarge,
        500 => Code::Internal,
        other => Code::from_http_status(other),
    }
}

fn format_message(
    status: u16,
    reason: Option<&str>,
    message: Option<&str>,
    details: Option<&Value>,
) -> String {
    let Some(message) = message else {
        return match reason {
            Some(reason) => format!("HTTP {status}: {reason}"),
            None => format!("HTTP {status}"),
        };
    };
    let Some(reason) = reason else {
        return format!("HTTP {status}: {}", message.trim());
    };
    let mut text = format!("{reason}: {message}");
    append_details(&mut text, details);

    text
}

fn append_details(text: &mut String, details: Option<&Value>) {
    append_document(text, details);
    append_errors(text, details);
    append_conflict(text, details);
}

fn append_document(text: &mut String, details: Option<&Value>) {
    if let Some(document) = details
        .and_then(|details| details.get("document"))
        .and_then(Value::as_str)
    {
        text.push_str(" (document: ");
        text.push_str(document);
        text.push(')');
    }
}

fn append_errors(text: &mut String, details: Option<&Value>) {
    let Some(errors) = details
        .and_then(|details| details.get("errors"))
        .and_then(Value::as_array)
    else {
        return;
    };
    let rendered = errors
        .iter()
        .filter_map(|error| {
            let field = error.get("field")?.as_str()?;
            let reason = error.get("reason")?.as_str()?;

            Some(format!("{field}: {reason}"))
        })
        .collect::<Vec<_>>()
        .join(", ");
    if !rendered.is_empty() {
        text.push_str(" [");
        text.push_str(&rendered);
        text.push(']');
    }
}

fn append_conflict(text: &mut String, details: Option<&Value>) {
    let (Some(uid), Some(version)) = (
        details
            .and_then(|details| details.get("uid"))
            .map(Value::to_string),
        details
            .and_then(|details| details.get("resource_version"))
            .map(Value::to_string),
    ) else {
        return;
    };
    text.push_str(" [uid: ");
    text.push_str(&uid);
    text.push_str(", resource_version: ");
    text.push_str(&version);
    text.push(']');
}

#[cfg(test)]
mod tests {
    use api::error::Code;
    use serde_json::json;

    use super::decode_body;

    #[test]
    fn maps_statuses_and_formats_envelopes() {
        // ARRANGE
        let invalid = json!({
            "reason": "Invalid",
            "message": "Link test-dummy0: mtu: OutOfRange",
            "details": {
                "document": "Link test-dummy0",
                "errors": [{"field": "mtu", "reason": "OutOfRange"}]
            }
        })
        .to_string();
        let conflict = json!({
            "reason": "Conflict",
            "message": "conflict with stored resource 1 at version 2",
            "details": {"uid": 1_u64, "resource_version": 2_u64}
        })
        .to_string();
        let cases = [
            (
                400,
                r#"{"reason":"BadRequest","message":"bad query"}"#,
                Code::InvalidRequest,
                "BadRequest: bad query",
            ),
            (422, invalid.as_str(), Code::InvalidRequest, "Invalid: Link"),
            (
                404,
                r#"{"reason":"NotFound","message":"resource not found"}"#,
                Code::NotFound,
                "NotFound: resource not found",
            ),
            (409, conflict.as_str(), Code::Conflict, "uid: 1"),
            (
                403,
                r#"{"reason":"Forbidden","message":"forbidden"}"#,
                Code::PermissionDenied,
                "Forbidden: forbidden",
            ),
            (
                410,
                r#"{"reason":"Gone","message":"watch history is no longer available"}"#,
                Code::InvalidRequest,
                "Gone: watch history",
            ),
            (
                413,
                r#"{"reason":"RequestTooLarge","message":"request body too large"}"#,
                Code::RequestTooLarge,
                "RequestTooLarge: request body too large",
            ),
            (
                500,
                r#"{"reason":"Internal","message":"internal error"}"#,
                Code::Internal,
                "Internal: internal error",
            ),
        ];

        // ACT & ASSERT
        for (status, body, code, expected) in cases {
            let error = decode_body(status, body.as_bytes());
            assert_eq!(error.code(), code, "status {status}");
            assert!(error.message().contains(expected), "{}", error.message());
        }
        let conflict_error = decode_body(409, conflict.as_bytes());
        assert!(conflict_error.message().contains("[uid: 1"));
        assert!(conflict_error.message().contains("resource_version: 2]"));
        let invalid_error = decode_body(422, invalid.as_bytes());
        assert!(
            invalid_error
                .message()
                .contains("(document: Link test-dummy0)")
        );
        assert!(invalid_error.message().contains("[mtu: OutOfRange]"));
    }

    #[test]
    fn falls_back_to_raw_body_and_status_formatting() {
        // ARRANGE

        // ACT
        let raw = decode_body(502, b"gateway unavailable");
        let empty = decode_body(500, b"");
        let reason_only = decode_body(404, br#"{"reason":"NotFound"}"#);
        let bare_message = decode_body(400, br#"{"message":"  bad input  "}"#);

        // ASSERT
        assert_eq!(raw.code(), Code::Internal);
        assert_eq!(raw.message(), "HTTP 502: gateway unavailable");
        assert_eq!(empty.code(), Code::Internal);
        assert_eq!(empty.message(), "HTTP 500");
        assert_eq!(reason_only.code(), Code::NotFound);
        assert_eq!(reason_only.message(), "HTTP 404: NotFound");
        assert_eq!(bare_message.message(), "HTTP 400: bad input");
    }
}
