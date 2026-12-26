//! Error codes and JSON error payload shared by every API endpoint.

use serde::{Deserialize, Serialize};

/// Machine-readable API error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// Request payload or parameters are invalid.
    InvalidRequest,
    /// Client certificate authentication is missing or invalid.
    Unauthenticated,
    /// Authenticated client lacks the required permission.
    PermissionDenied,
    /// Requested resource does not exist.
    NotFound,
    /// Path exists but does not accept the request method.
    MethodNotAllowed,
    /// Resource already exists.
    AlreadyExists,
    /// Request conflicts with current resource state.
    Conflict,
    /// Precondition required for the operation failed.
    FailedPrecondition,
    /// System has not been installed yet.
    NotInstalled,
    /// Request body exceeds the allowed size.
    RequestTooLarge,
    /// Request content type is unsupported.
    UnsupportedMediaType,
    /// Operation is not implemented.
    Unimplemented,
    /// Backend service is unavailable.
    Unavailable,
    /// Operation exceeded its deadline.
    Timeout,
    /// Unexpected server failure.
    Internal,
}

impl Code {
    /// Returns the HTTP status code associated with this error code.
    #[must_use = "the HTTP status is needed to build error responses"]
    pub const fn http_status(self) -> u16 {
        match self {
            Self::InvalidRequest => 400,
            Self::Unauthenticated => 401,
            Self::PermissionDenied => 403,
            Self::NotFound => 404,
            Self::MethodNotAllowed => 405,
            Self::AlreadyExists | Self::Conflict => 409,
            Self::FailedPrecondition | Self::NotInstalled => 412,
            Self::RequestTooLarge => 413,
            Self::UnsupportedMediaType => 415,
            Self::Internal => 500,
            Self::Unimplemented => 501,
            Self::Unavailable => 503,
            Self::Timeout => 504,
        }
    }

    /// Maps an HTTP status code back to an API error code.
    ///
    /// Unknown statuses fall back to [`Code::Internal`].
    #[must_use = "callers need the mapped error code"]
    pub const fn from_http_status(status: u16) -> Self {
        match status {
            400 => Self::InvalidRequest,
            401 => Self::Unauthenticated,
            403 => Self::PermissionDenied,
            404 => Self::NotFound,
            405 => Self::MethodNotAllowed,
            409 => Self::Conflict,
            412 => Self::FailedPrecondition,
            413 => Self::RequestTooLarge,
            415 => Self::UnsupportedMediaType,
            501 => Self::Unimplemented,
            503 => Self::Unavailable,
            504 => Self::Timeout,
            _ => Self::Internal,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::Unauthenticated => "unauthenticated",
            Self::PermissionDenied => "permission_denied",
            Self::NotFound => "not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::AlreadyExists => "already_exists",
            Self::Conflict => "conflict",
            Self::FailedPrecondition => "failed_precondition",
            Self::NotInstalled => "not_installed",
            Self::RequestTooLarge => "request_too_large",
            Self::UnsupportedMediaType => "unsupported_media_type",
            Self::Unimplemented => "unimplemented",
            Self::Unavailable => "unavailable",
            Self::Timeout => "timeout",
            Self::Internal => "internal",
        }
    }
}

/// Structured API error payload serialized as `code` and `message`.
#[expect(
    clippy::error_impl_error,
    reason = "Error is the contract-mandated API error type"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Error {
    /// Machine-readable error code.
    pub code: Code,
    /// Human-readable error detail.
    pub message: String,
}

impl Error {
    /// Creates an error with the given code and message.
    #[must_use = "constructors return the error value to use"]
    pub fn new<S: Into<String>>(code: Code, message: S) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Creates an [`Code::InvalidRequest`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn invalid_request<S: Into<String>>(message: S) -> Self {
        Self::new(Code::InvalidRequest, message)
    }

    /// Creates an [`Code::Unauthenticated`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn unauthenticated<S: Into<String>>(message: S) -> Self {
        Self::new(Code::Unauthenticated, message)
    }

    /// Creates an [`Code::PermissionDenied`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn permission_denied<S: Into<String>>(message: S) -> Self {
        Self::new(Code::PermissionDenied, message)
    }

    /// Creates an [`Code::NotFound`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn not_found<S: Into<String>>(message: S) -> Self {
        Self::new(Code::NotFound, message)
    }

    /// Creates an [`Code::MethodNotAllowed`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn method_not_allowed<S: Into<String>>(message: S) -> Self {
        Self::new(Code::MethodNotAllowed, message)
    }

    /// Creates an [`Code::AlreadyExists`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn already_exists<S: Into<String>>(message: S) -> Self {
        Self::new(Code::AlreadyExists, message)
    }

    /// Creates an [`Code::Conflict`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn conflict<S: Into<String>>(message: S) -> Self {
        Self::new(Code::Conflict, message)
    }

    /// Creates an [`Code::FailedPrecondition`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn failed_precondition<S: Into<String>>(message: S) -> Self {
        Self::new(Code::FailedPrecondition, message)
    }

    /// Creates an [`Code::NotInstalled`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn not_installed<S: Into<String>>(message: S) -> Self {
        Self::new(Code::NotInstalled, message)
    }

    /// Creates an [`Code::RequestTooLarge`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn request_too_large<S: Into<String>>(message: S) -> Self {
        Self::new(Code::RequestTooLarge, message)
    }

    /// Creates an [`Code::UnsupportedMediaType`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn unsupported_media_type<S: Into<String>>(message: S) -> Self {
        Self::new(Code::UnsupportedMediaType, message)
    }

    /// Creates an [`Code::Unimplemented`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn unimplemented<S: Into<String>>(message: S) -> Self {
        Self::new(Code::Unimplemented, message)
    }

    /// Creates an [`Code::Unavailable`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn unavailable<S: Into<String>>(message: S) -> Self {
        Self::new(Code::Unavailable, message)
    }

    /// Creates an [`Code::Timeout`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn timeout<S: Into<String>>(message: S) -> Self {
        Self::new(Code::Timeout, message)
    }

    /// Creates an [`Code::Internal`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn internal<S: Into<String>>(message: S) -> Self {
        Self::new(Code::Internal, message)
    }

    /// Returns the error code.
    #[must_use = "callers need the error code to map failures"]
    pub const fn code(&self) -> Code {
        self.code
    }

    /// Returns the error message.
    #[must_use = "callers need the error message to report failures"]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.message.is_empty() {
            f.write_str(self.code.name())
        } else {
            f.write_str(&self.message)
        }
    }
}

impl core::error::Error for Error {}
