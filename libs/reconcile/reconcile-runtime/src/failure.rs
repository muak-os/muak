//! Runtime error types and API envelope inspection.

use core::error::Error;
use core::fmt;

use serde_json::Value;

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
    /// The catalog payload did not match the wire shape.
    MalformedCatalog(String),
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
            Self::MalformedCatalog(ref message) => write!(f, "malformed catalog: {message}"),
        }
    }
}

/// Error returned by runtime watcher, controller, executor, and API helper operations.
#[derive(Debug)]
pub enum RuntimeError {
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
    /// Queue operation failed.
    Queue(reconcile_queue::QueueError),
    /// Extension callback or connection state reported another failure.
    Other(String),
}

impl RuntimeError {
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
            Self::Resolve(_)
            | Self::Io(_)
            | Self::Json(_)
            | Self::Decode(_)
            | Self::Queue(_)
            | Self::Other(_) => None,
        }
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Api(ref error) => error.fmt(f),
            Self::Resolve(ref error) => error.fmt(f),
            Self::Io(ref error) => write!(f, "I/O error: {error}"),
            Self::Json(ref error) => write!(f, "JSON error: {error}"),
            Self::Decode(ref message) => write!(f, "decode error: {message}"),
            Self::Queue(ref error) => match *error {
                reconcile_queue::QueueError::Full => f.write_str("queue error: full"),
                reconcile_queue::QueueError::Invalid => f.write_str("queue error: invalid key"),
                reconcile_queue::QueueError::Exhausted => {
                    f.write_str("queue error: attempts exhausted")
                }
            },
            Self::Other(ref message) => f.write_str(message),
        }
    }
}

impl Error for RuntimeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match *self {
            Self::Io(ref error) => Some(error),
            Self::Json(ref error) => Some(error),
            Self::Api(_) | Self::Resolve(_) | Self::Decode(_) | Self::Queue(_) | Self::Other(_) => {
                None
            }
        }
    }
}

impl From<ApiCallError> for RuntimeError {
    fn from(error: ApiCallError) -> Self {
        Self::Api(error)
    }
}

impl From<ResolveError> for RuntimeError {
    fn from(error: ResolveError) -> Self {
        Self::Resolve(error)
    }
}

impl From<std::io::Error> for RuntimeError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for RuntimeError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

impl From<reconcile_queue::QueueError> for RuntimeError {
    fn from(error: reconcile_queue::QueueError) -> Self {
        Self::Queue(error)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ApiCallError, ResolveError, RuntimeError};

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
    fn runtime_error_wraps_classification_and_display() {
        // ARRANGE
        let conflict = RuntimeError::from(api_error(409, Some("Conflict")));
        let not_found = RuntimeError::from(api_error(404, None));
        let gone = RuntimeError::from(api_error(410, None));
        let resolve = RuntimeError::from(ResolveError::UnknownApiVersion(String::from("v1")));
        let decode = RuntimeError::decode("bad shape");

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
}
