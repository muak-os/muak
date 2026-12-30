//! Wire vocabulary, catalog, and client error types.

use core::fmt;

use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;

/// Error resolving a kind from the catalog.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type lives in the error module"
)]
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ResolveError {
    /// The catalog has no resource definition for the API version.
    #[error("unknown api_version `{0}`")]
    UnknownApiVersion(String),
    /// The API version exists but has no definition for the kind.
    #[error("unknown kind `{kind}` for api_version `{api_version}`")]
    UnknownKind {
        /// Requested API version.
        api_version: String,
        /// Requested kind name.
        kind: String,
    },
    /// The catalog has no collection matching the alias.
    #[error("unknown resource '{0}'")]
    UnknownAlias(String),
    /// The catalog payload did not match the wire shape.
    #[error("malformed catalog: {0}")]
    MalformedCatalog(String),
}

/// Error returned while parsing or resolving wire and catalog values.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type lives in the error module"
)]
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum WireError {
    /// Catalog kind resolution failed.
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    /// Wire payload did not match the expected shape.
    #[error("decode error: {0}")]
    Decode(String),
    /// Invalid input or another wire failure.
    #[error("{0}")]
    Other(String),
}

impl WireError {
    /// Builds a decode failure with a message.
    #[must_use = "the failure must be returned to the caller"]
    pub fn decode<S: Into<String>>(message: S) -> Self {
        Self::Decode(message.into())
    }
}

/// Error returned by an API call carrying its HTTP status and error envelope fields.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type lives in the error module"
)]
#[derive(Clone, Debug, PartialEq, Error)]
#[error(
    "{}",
    ApiCallText::new(*status, reason.as_deref(), message.as_deref())
)]
pub struct ApiCallError {
    /// HTTP status code of the failed response.
    pub status: u16,
    /// Envelope reason variant when the body was a JSON error envelope.
    pub reason: Option<String>,
    /// Envelope message when present.
    pub message: Option<String>,
    /// Envelope details object when present.
    pub details: Option<Value>,
}

impl ApiCallError {
    /// Builds an error from a response status and raw body, falling back to the raw body text.
    #[must_use = "the error must be returned to the caller"]
    pub fn from_response(status: u16, body: &[u8]) -> Self {
        if let Ok(envelope) = serde_json::from_slice::<ErrorEnvelope>(body)
            && (envelope.reason.is_some()
                || envelope.message.is_some()
                || envelope.details.is_some())
        {
            return Self {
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

        Self {
            status,
            reason: None,
            message,
            details: None,
        }
    }

    /// Returns whether the failure represents an optimistic concurrency conflict.
    #[must_use = "the conflict classification must be checked"]
    pub fn is_conflict(&self) -> bool {
        self.status == 409 || self.reason.as_deref() == Some("Conflict")
    }

    /// Returns whether the failure represents a missing resource.
    #[must_use = "the not-found classification must be checked"]
    pub fn is_not_found(&self) -> bool {
        self.status == 404 || self.reason.as_deref() == Some("NotFound")
    }

    /// Returns whether the failure represents a stale or future watch cursor.
    #[must_use = "the gone classification must be checked"]
    pub fn is_gone(&self) -> bool {
        self.status == 410 || self.reason.as_deref() == Some("Gone")
    }

    /// Formats the error as a single user-facing line including reason, message and details.
    #[must_use = "the formatted error must be displayed"]
    pub fn format_message(&self) -> String {
        let Some(message) = self.message.as_deref() else {
            return match self.reason.as_deref() {
                Some(reason) => format!("HTTP {}: {reason}", self.status),
                None => format!("HTTP {}", self.status),
            };
        };
        let Some(reason) = self.reason.as_deref() else {
            return format!("HTTP {}: {}", self.status, message.trim());
        };
        let mut text = format!("{reason}: {message}");
        append_details(&mut text, self.details.as_ref());

        text
    }
}

/// Error returned by transport-neutral client operations.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type lives in the error module"
)]
#[derive(Debug, Error)]
pub enum ClientError<E> {
    /// Transport failed while performing the operation.
    #[error("transport error: {0}")]
    Transport(E),
    /// Catalog resolution or wire payload parsing failed.
    #[error(transparent)]
    Wire(#[from] WireError),
    /// Decoded payload or pagination state was invalid.
    #[error("decode error: {0}")]
    Decode(String),
}

impl<E> ClientError<E> {
    /// Wraps a transport error.
    #[must_use = "the error must be returned to the caller"]
    pub const fn transport(error: E) -> Self {
        Self::Transport(error)
    }

    /// Builds a decode failure with a message.
    #[must_use = "the error must be returned to the caller"]
    pub fn decode<S: Into<String>>(message: S) -> Self {
        Self::Decode(message.into())
    }
}

struct ApiCallText<'a> {
    status: u16,
    reason: Option<&'a str>,
    message: Option<&'a str>,
}

impl<'a> ApiCallText<'a> {
    const fn new(status: u16, reason: Option<&'a str>, message: Option<&'a str>) -> Self {
        Self {
            status,
            reason,
            message,
        }
    }
}

impl fmt::Display for ApiCallText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "API error status {}", self.status)?;
        if let Some(reason) = self.reason {
            write!(f, " ({reason})")?;
        }
        if let Some(message) = self.message {
            write!(f, ": {message}")?;
        }

        Ok(())
    }
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    reason: Option<String>,
    message: Option<String>,
    details: Option<Value>,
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
    use core::error::Error as _;
    use core::fmt;

    use serde_json::json;

    use super::{ApiCallError, ClientError, ResolveError, WireError};

    #[derive(Debug, PartialEq, Eq)]
    struct FakeTransport;

    impl fmt::Display for FakeTransport {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("link down")
        }
    }

    fn api_error(status: u16, reason: Option<&str>) -> ApiCallError {
        ApiCallError {
            status,
            reason: reason.map(str::to_owned),
            message: Some(String::from("failure")),
            details: Some(json!({"uid": 2_u64})),
        }
    }

    #[test]
    fn resolve_error_display_matches_the_wire_contract() {
        // ARRANGE
        let errors = [
            ResolveError::UnknownApiVersion(String::from("v1")),
            ResolveError::UnknownKind {
                api_version: String::from("v1"),
                kind: String::from("Widget"),
            },
            ResolveError::UnknownAlias(String::from("widgets")),
            ResolveError::MalformedCatalog(String::from("kinds[0]: bad")),
        ];

        // ACT
        let texts = errors.map(|error| error.to_string());

        // ASSERT
        assert_eq!(
            texts,
            [
                "unknown api_version `v1`",
                "unknown kind `Widget` for api_version `v1`",
                "unknown resource 'widgets'",
                "malformed catalog: kinds[0]: bad",
            ]
        );
    }

    #[test]
    fn wire_error_wraps_resolve_and_display() {
        // ARRANGE
        let resolve = WireError::from(ResolveError::UnknownAlias(String::from("widgets")));
        let decode = WireError::decode("bad shape");
        let other = WireError::Other(String::from("bad input"));

        // ACT
        let texts = [resolve.to_string(), decode.to_string(), other.to_string()];

        // ASSERT
        assert_eq!(
            texts,
            [
                "unknown resource 'widgets'",
                "decode error: bad shape",
                "bad input"
            ]
        );
        assert!(matches!(
            resolve,
            WireError::Resolve(ResolveError::UnknownAlias(_))
        ));
        assert!(matches!(decode, WireError::Decode(ref message) if message == "bad shape"));
    }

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
        let error = ApiCallError::from_response(409, body.as_bytes());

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
        let empty_body = b"";

        // ACT
        let error = ApiCallError::from_response(503, body);
        let malformed_error = ApiCallError::from_response(400, malformed);
        let empty_error = ApiCallError::from_response(500, empty_object);
        let empty_body_error = ApiCallError::from_response(500, empty_body);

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
        assert_eq!(empty_body_error.message, None);
    }

    #[test]
    fn classifies_status_and_reason_variants() {
        // ARRANGE
        let conflict_status = api_error(409, None);
        let conflict_reason = api_error(422, Some("Conflict"));
        let not_found = api_error(404, Some("NotFound"));
        let gone = api_error(410, None);
        let other = api_error(500, Some("Internal"));

        // ACT
        let conflict_flags = (
            conflict_status.is_conflict(),
            conflict_reason.is_conflict(),
            other.is_conflict(),
        );
        let not_found_flags = (not_found.is_not_found(), other.is_not_found());
        let gone_flags = (gone.is_gone(), other.is_gone());

        // ASSERT
        assert_eq!(conflict_flags, (true, true, false));
        assert_eq!(not_found_flags, (true, false));
        assert_eq!(gone_flags, (true, false));
    }

    #[test]
    fn format_message_includes_reason_message_and_details() {
        // ARRANGE
        let invalid = ApiCallError {
            status: 422,
            reason: Some(String::from("Invalid")),
            message: Some(String::from("Link test-dummy0: mtu: OutOfRange")),
            details: Some(json!({
                "document": "Link test-dummy0",
                "errors": [{ "field": "mtu", "reason": "OutOfRange" }],
            })),
        };
        let conflict = ApiCallError {
            status: 409,
            reason: Some(String::from("Conflict")),
            message: Some(String::from("conflict with stored resource 1 at version 2")),
            details: Some(json!({ "uid": 1_u64, "resource_version": 2_u64 })),
        };
        let not_found = ApiCallError {
            status: 404,
            reason: Some(String::from("NotFound")),
            message: Some(String::from("resource not found")),
            details: None,
        };

        // ACT
        let invalid_text = invalid.format_message();
        let conflict_text = conflict.format_message();
        let not_found_text = not_found.format_message();

        // ASSERT
        assert!(invalid_text.contains("Invalid"));
        assert!(invalid_text.contains("Link test-dummy0: mtu: OutOfRange"));
        assert!(invalid_text.contains("document: Link test-dummy0"));
        assert!(invalid_text.contains("mtu: OutOfRange"));
        assert!(conflict_text.contains("uid: 1"));
        assert!(conflict_text.contains("resource_version: 2"));
        assert_eq!(not_found_text, "NotFound: resource not found");
    }

    #[test]
    fn format_message_falls_back_to_status_and_message() {
        // ARRANGE
        let raw = ApiCallError {
            status: 502,
            reason: None,
            message: Some(String::from("gateway error")),
            details: None,
        };
        let missing = ApiCallError {
            status: 500,
            reason: None,
            message: None,
            details: None,
        };
        let reason_only = ApiCallError {
            status: 404,
            reason: Some(String::from("NotFound")),
            message: None,
            details: None,
        };

        // ACT
        let raw_text = raw.format_message();
        let missing_text = missing.format_message();
        let reason_only_text = reason_only.format_message();

        // ASSERT
        assert_eq!(raw_text, "HTTP 502: gateway error");
        assert_eq!(missing_text, "HTTP 500");
        assert_eq!(reason_only_text, "HTTP 404: NotFound");
    }

    #[test]
    fn display_includes_status_reason_and_message() {
        // ARRANGE
        let error = api_error(409, Some("Conflict"));
        let bare = ApiCallError {
            status: 500,
            reason: None,
            message: None,
            details: None,
        };

        // ACT
        let texts = (error.to_string(), bare.to_string());

        // ASSERT
        assert_eq!(texts.0, "API error status 409 (Conflict): failure");
        assert_eq!(texts.1, "API error status 500");
    }

    #[test]
    fn client_error_wraps_transport_wire_and_decode() {
        // ARRANGE
        let transport = ClientError::transport(FakeTransport);
        let wire = ClientError::<FakeTransport>::from(WireError::from(ResolveError::UnknownAlias(
            String::from("widgets"),
        )));
        let decode = ClientError::<FakeTransport>::decode("bad shape");

        // ACT
        let texts = [transport.to_string(), wire.to_string(), decode.to_string()];
        let source = wire.source().is_some();

        // ASSERT
        assert_eq!(
            texts,
            [
                "transport error: link down",
                "unknown resource 'widgets'",
                "decode error: bad shape",
            ]
        );
        assert!(matches!(transport, ClientError::Transport(FakeTransport)));
        assert!(!source);
    }
}
