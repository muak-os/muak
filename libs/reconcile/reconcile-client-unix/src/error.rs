//! Unix client error types and API error envelope formatting.

use core::fmt;

use reconcile_client::error::{ResolveError, WireError};
use serde_json::Value;
use thiserror::Error;

use crate::envelope;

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

/// Error returned by reconcile API client operations.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type lives in the error module"
)]
#[derive(Debug, Error)]
pub enum ClientError {
    /// API call failed with a non-success response or watch error envelope.
    #[error(transparent)]
    Api(#[from] ApiCallError),
    /// Catalog kind resolution failed.
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    /// Transport or socket I/O failed.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// JSON serialization or deserialization failed.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// Wire payload did not match the expected shape.
    #[error("decode error: {0}")]
    Decode(String),
    /// Invalid input or another client failure.
    #[error("{0}")]
    Other(String),
}

impl ApiCallError {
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
        envelope::append_details(&mut text, self.details.as_ref());

        text
    }
}

impl ClientError {
    /// Returns whether the failure represents an optimistic concurrency conflict.
    #[must_use = "the conflict classification must be checked"]
    pub fn is_conflict(&self) -> bool {
        self.api_error().is_some_and(ApiCallError::is_conflict)
    }

    /// Returns whether the failure represents a missing resource.
    #[must_use = "the not-found classification must be checked"]
    pub fn is_not_found(&self) -> bool {
        self.api_error().is_some_and(ApiCallError::is_not_found)
    }

    /// Returns whether the failure represents a stale or future watch cursor.
    #[must_use = "the gone classification must be checked"]
    pub fn is_gone(&self) -> bool {
        self.api_error().is_some_and(ApiCallError::is_gone)
    }

    /// Builds a decode failure with a message.
    #[must_use = "the failure must be returned to the caller"]
    pub fn decode<S: Into<String>>(message: S) -> Self {
        Self::Decode(message.into())
    }

    const fn api_error(&self) -> Option<&ApiCallError> {
        match *self {
            Self::Api(ref error) => Some(error),
            Self::Resolve(_) | Self::Io(_) | Self::Json(_) | Self::Decode(_) | Self::Other(_) => {
                None
            }
        }
    }
}

impl From<WireError> for ClientError {
    fn from(error: WireError) -> Self {
        match error {
            WireError::Resolve(error) => Self::Resolve(error),
            WireError::Decode(message) => Self::Decode(message),
            WireError::Other(message) => Self::Other(message),
        }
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

#[cfg(test)]
mod tests {
    use core::error::Error as _;

    use reconcile_client::error::{ResolveError, WireError};
    use serde_json::json;

    use super::{ApiCallError, ClientError};

    fn api_error(status: u16, reason: Option<&str>) -> ApiCallError {
        ApiCallError {
            status,
            reason: reason.map(str::to_owned),
            message: Some(String::from("failure")),
            details: Some(json!({"uid": 2_u64})),
        }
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
    fn error_wraps_classification_and_display() {
        // ARRANGE
        let conflict = ClientError::from(api_error(409, Some("Conflict")));
        let not_found = ClientError::from(api_error(404, None));
        let gone = ClientError::from(api_error(410, None));
        let resolve = ClientError::from(ResolveError::UnknownApiVersion(String::from("v1")));
        let decode = ClientError::decode("bad shape");

        // ACT
        let flags = (
            conflict.is_conflict(),
            not_found.is_not_found(),
            gone.is_gone(),
            decode.is_conflict(),
        );

        // ASSERT
        assert_eq!(flags, (true, true, true, false));
        assert_eq!(
            conflict.to_string(),
            "API error status 409 (Conflict): failure"
        );
        assert_eq!(resolve.to_string(), "unknown api_version `v1`");
        assert_eq!(decode.to_string(), "decode error: bad shape");
    }

    #[test]
    fn source_reports_only_io_and_json() {
        // ARRANGE
        let io = ClientError::from(std::io::Error::other("io"));
        let json = ClientError::from(serde_json::from_str::<u8>("{").unwrap_err());
        let api = ClientError::from(api_error(500, None));
        let resolve = ClientError::from(ResolveError::UnknownApiVersion(String::from("v1")));

        // ACT
        let sources = (
            io.source().is_some(),
            json.source().is_some(),
            api.source().is_none(),
            resolve.source().is_none(),
        );

        // ASSERT
        assert_eq!(sources, (true, true, true, true));
    }

    #[test]
    fn resolves_unknown_alias_display() {
        // ARRANGE
        let error = ResolveError::UnknownAlias(String::from("widgets"));
        let wrapped = ClientError::from(error.clone());

        // ACT
        let resolve_text = error.to_string();
        let wrapped_text = wrapped.to_string();

        // ASSERT
        assert_eq!(resolve_text, "unknown resource 'widgets'");
        assert_eq!(wrapped_text, "unknown resource 'widgets'");
    }

    #[test]
    fn wraps_wire_errors_without_changing_display() {
        // ARRANGE
        let resolve = WireError::Resolve(ResolveError::UnknownKind {
            api_version: String::from("v1"),
            kind: String::from("Widget"),
        });
        let decode = WireError::Decode(String::from("bad shape"));
        let other = WireError::Other(String::from("bad input"));

        // ACT
        let resolve_error = ClientError::from(resolve);
        let decode_error = ClientError::from(decode);
        let other_error = ClientError::from(other);

        // ASSERT
        assert!(matches!(resolve_error, ClientError::Resolve(_)));
        assert_eq!(
            resolve_error.to_string(),
            "unknown kind `Widget` for api_version `v1`"
        );
        assert!(matches!(decode_error, ClientError::Decode(ref message) if message == "bad shape"));
        assert_eq!(decode_error.to_string(), "decode error: bad shape");
        assert!(matches!(other_error, ClientError::Other(ref message) if message == "bad input"));
        assert_eq!(other_error.to_string(), "bad input");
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
}
