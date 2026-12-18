//! Client error types and API error envelope formatting.

use core::error::Error as CoreError;
use core::fmt;

use serde_json::Value;

use crate::envelope;

/// Error returned by an API call carrying its HTTP status and error envelope fields.
#[derive(Clone, Debug, PartialEq)]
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

/// Error resolving a kind from the catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    /// The catalog has no resource definition for the API version.
    UnknownApiVersion(String),
    /// The API version exists but has no definition for the kind.
    UnknownKind {
        /// Requested API version.
        api_version: String,
        /// Requested kind name.
        kind: String,
    },
    /// The catalog has no collection matching the alias.
    UnknownAlias(String),
    /// The catalog payload did not match the wire shape.
    MalformedCatalog(String),
}

/// Error returned by reconcile API client operations.
#[derive(Debug)]
pub enum ClientError {
    /// API call failed with a non-success response or watch error envelope.
    Api(ApiCallError),
    /// Catalog kind resolution failed.
    Resolve(ResolveError),
    /// Transport or socket I/O failed.
    Io(std::io::Error),
    /// JSON serialization or deserialization failed.
    Json(serde_json::Error),
    /// Wire payload did not match the expected shape.
    Decode(String),
    /// Invalid input or another client failure.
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

impl fmt::Display for ApiCallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "API error status {}", self.status)?;
        if let Some(reason) = self.reason.as_deref() {
            write!(f, " ({reason})")?;
        }
        if let Some(message) = self.message.as_deref() {
            write!(f, ": {message}")?;
        }

        Ok(())
    }
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::UnknownApiVersion(ref api_version) => {
                write!(f, "unknown api_version `{api_version}`")
            }
            Self::UnknownKind {
                ref api_version,
                ref kind,
            } => write!(f, "unknown kind `{kind}` for api_version `{api_version}`"),
            Self::UnknownAlias(ref alias) => write!(f, "unknown resource '{alias}'"),
            Self::MalformedCatalog(ref message) => write!(f, "malformed catalog: {message}"),
        }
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

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Api(ref error) => error.fmt(f),
            Self::Resolve(ref error) => error.fmt(f),
            Self::Io(ref error) => write!(f, "I/O error: {error}"),
            Self::Json(ref error) => write!(f, "JSON error: {error}"),
            Self::Decode(ref message) => write!(f, "decode error: {message}"),
            Self::Other(ref message) => f.write_str(message),
        }
    }
}

impl CoreError for ClientError {
    fn source(&self) -> Option<&(dyn CoreError + 'static)> {
        match *self {
            Self::Io(ref error) => Some(error),
            Self::Json(ref error) => Some(error),
            Self::Api(_) | Self::Resolve(_) | Self::Decode(_) | Self::Other(_) => None,
        }
    }
}

impl From<ApiCallError> for ClientError {
    fn from(error: ApiCallError) -> Self {
        Self::Api(error)
    }
}

impl From<ResolveError> for ClientError {
    fn from(error: ResolveError) -> Self {
        Self::Resolve(error)
    }
}

impl From<std::io::Error> for ClientError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for ClientError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ApiCallError, ClientError, ResolveError};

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
