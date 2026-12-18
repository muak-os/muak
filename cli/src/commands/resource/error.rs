use anyhow::Result;
use reconcile_api_unix::client::Response;
use serde_json::Value;

/// Returns the response JSON when successful, or a formatted API error otherwise.
///
/// # Errors
///
/// Returns the formatted API error envelope for non-success status codes, or the JSON parse error.
pub(crate) fn success_json(response: &Response) -> Result<Value> {
    if !response.is_success() {
        return Err(anyhow::anyhow!(
            "{}",
            format_error(response.status, &response.body)
        ));
    }

    response
        .json()
        .map_err(|error| anyhow::anyhow!("invalid JSON response: {error}"))
}

/// Formats a non-success HTTP response body as a single user-facing error message.
pub(crate) fn format_error(status: u16, body: &[u8]) -> String {
    let Ok(Value::Object(envelope)) = serde_json::from_slice::<Value>(body) else {
        return fallback_error(status, body);
    };
    let (Some(reason), Some(message)) = (
        envelope.get("reason").and_then(Value::as_str),
        envelope.get("message").and_then(Value::as_str),
    ) else {
        return fallback_error(status, body);
    };
    let mut text = format!("{reason}: {message}");
    let details = envelope.get("details");
    append_document(&mut text, details);
    append_errors(&mut text, details);
    append_conflict(&mut text, details);

    text
}

fn fallback_error(status: u16, body: &[u8]) -> String {
    format!("HTTP {status}: {}", String::from_utf8_lossy(body).trim())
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
    use reconcile_api_unix::client::Response;
    use serde_json::json;

    use super::{format_error, success_json};

    #[test]
    fn invalid_envelope_includes_reason_message_and_details() {
        // ARRANGE
        let body = serde_json::to_vec(&json!({
            "reason": "Invalid",
            "message": "Link muak-dummy0: mtu: OutOfRange",
            "details": {
                "document": "Link muak-dummy0",
                "errors": [{ "field": "mtu", "reason": "OutOfRange" }],
            },
        }))
        .unwrap();

        // ACT
        let text = format_error(422, &body);

        // ASSERT
        assert!(text.contains("Invalid"));
        assert!(text.contains("Link muak-dummy0: mtu: OutOfRange"));
        assert!(text.contains("document: Link muak-dummy0"));
        assert!(text.contains("mtu: OutOfRange"));
    }

    #[test]
    fn conflict_envelope_includes_uid_and_resource_version() {
        // ARRANGE
        let body = serde_json::to_vec(&json!({
            "reason": "Conflict",
            "message": "conflict with stored resource 1 at version 2",
            "details": { "uid": 1_u64, "resource_version": 2_u64 },
        }))
        .unwrap();

        // ACT
        let text = format_error(409, &body);

        // ASSERT
        assert!(text.contains("Conflict"));
        assert!(text.contains("uid: 1"));
        assert!(text.contains("resource_version: 2"));
    }

    #[test]
    fn not_found_envelope_is_readable() {
        // ARRANGE
        let body = serde_json::to_vec(&json!({
            "reason": "NotFound",
            "message": "resource not found",
        }))
        .unwrap();

        // ACT
        let text = format_error(404, &body);

        // ASSERT
        assert_eq!(text, "NotFound: resource not found");
    }

    #[test]
    fn non_json_body_falls_back_to_status_and_text() {
        // ARRANGE
        let body = b"gateway error";

        // ACT
        let text = format_error(502, body);

        // ASSERT
        assert_eq!(text, "HTTP 502: gateway error");
    }

    #[test]
    fn object_without_reason_and_message_includes_status_and_body() {
        // ARRANGE
        let empty = b"{}";
        let other = serde_json::to_vec(&json!({ "error": "bad gateway" })).unwrap();
        let non_string = br#"{"reason":1,"message":null}"#;

        // ACT
        let empty_text = format_error(500, empty);
        let other_text = format_error(502, &other);
        let non_string_text = format_error(400, non_string);

        // ASSERT
        assert_eq!(empty_text, "HTTP 500: {}");
        assert_eq!(other_text, "HTTP 502: {\"error\":\"bad gateway\"}");
        assert_eq!(non_string_text, "HTTP 400: {\"reason\":1,\"message\":null}");
    }

    #[test]
    fn success_json_returns_error_envelope_for_non_success_response() {
        // ARRANGE
        let body = serde_json::to_vec(&json!({
            "reason": "NotFound",
            "message": "resource not found",
        }))
        .unwrap();
        let response = Response {
            status: 404,
            content_type: Some(String::from("application/json")),
            body,
        };

        // ACT
        let error = success_json(&response).unwrap_err();

        // ASSERT
        assert_eq!(error.to_string(), "NotFound: resource not found");
    }

    #[test]
    fn success_json_rejects_invalid_success_body() {
        // ARRANGE
        let response = Response {
            status: 200,
            content_type: Some(String::from("application/json")),
            body: b"not-json".to_vec(),
        };

        // ACT
        let error = success_json(&response).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("invalid JSON response"));
    }
}
