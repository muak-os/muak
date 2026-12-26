//! Error codes and JSON error payload shared by every API endpoint.

use serde::{Deserialize, Serialize};
use thiserror::Error as ThisError;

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
    clippy::module_name_repetitions,
    reason = "ApiError is the canonical API error type"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ThisError)]
#[error("{}", display(message, *code))]
pub struct ApiError {
    /// Machine-readable error code.
    pub code: Code,
    /// Human-readable error detail.
    pub message: String,
}

impl ApiError {
    /// Creates an error with the given code and message.
    #[must_use = "constructors return the error value to use"]
    pub fn new<S: Into<String>>(code: Code, message: S) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Creates a [`Code::InvalidRequest`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn invalid_request<S: Into<String>>(message: S) -> Self {
        Self::new(Code::InvalidRequest, message)
    }

    /// Creates a [`Code::Unauthenticated`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn unauthenticated<S: Into<String>>(message: S) -> Self {
        Self::new(Code::Unauthenticated, message)
    }

    /// Creates a [`Code::PermissionDenied`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn permission_denied<S: Into<String>>(message: S) -> Self {
        Self::new(Code::PermissionDenied, message)
    }

    /// Creates a [`Code::NotFound`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn not_found<S: Into<String>>(message: S) -> Self {
        Self::new(Code::NotFound, message)
    }

    /// Creates a [`Code::MethodNotAllowed`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn method_not_allowed<S: Into<String>>(message: S) -> Self {
        Self::new(Code::MethodNotAllowed, message)
    }

    /// Creates a [`Code::AlreadyExists`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn already_exists<S: Into<String>>(message: S) -> Self {
        Self::new(Code::AlreadyExists, message)
    }

    /// Creates a [`Code::Conflict`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn conflict<S: Into<String>>(message: S) -> Self {
        Self::new(Code::Conflict, message)
    }

    /// Creates a [`Code::FailedPrecondition`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn failed_precondition<S: Into<String>>(message: S) -> Self {
        Self::new(Code::FailedPrecondition, message)
    }

    /// Creates a [`Code::NotInstalled`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn not_installed<S: Into<String>>(message: S) -> Self {
        Self::new(Code::NotInstalled, message)
    }

    /// Creates a [`Code::RequestTooLarge`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn request_too_large<S: Into<String>>(message: S) -> Self {
        Self::new(Code::RequestTooLarge, message)
    }

    /// Creates a [`Code::UnsupportedMediaType`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn unsupported_media_type<S: Into<String>>(message: S) -> Self {
        Self::new(Code::UnsupportedMediaType, message)
    }

    /// Creates a [`Code::Unimplemented`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn unimplemented<S: Into<String>>(message: S) -> Self {
        Self::new(Code::Unimplemented, message)
    }

    /// Creates a [`Code::Unavailable`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn unavailable<S: Into<String>>(message: S) -> Self {
        Self::new(Code::Unavailable, message)
    }

    /// Creates a [`Code::Timeout`] error.
    #[must_use = "constructors return the error value to use"]
    pub fn timeout<S: Into<String>>(message: S) -> Self {
        Self::new(Code::Timeout, message)
    }

    /// Creates a [`Code::Internal`] error.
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

const fn display(message: &str, code: Code) -> &str {
    if message.is_empty() {
        code.name()
    } else {
        message
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::{ApiError, Code};

    const CODE_TABLE: [(Code, &str, u16); 15] = [
        (Code::InvalidRequest, "invalid_request", 400),
        (Code::Unauthenticated, "unauthenticated", 401),
        (Code::PermissionDenied, "permission_denied", 403),
        (Code::NotFound, "not_found", 404),
        (Code::MethodNotAllowed, "method_not_allowed", 405),
        (Code::AlreadyExists, "already_exists", 409),
        (Code::Conflict, "conflict", 409),
        (Code::FailedPrecondition, "failed_precondition", 412),
        (Code::NotInstalled, "not_installed", 412),
        (Code::RequestTooLarge, "request_too_large", 413),
        (Code::UnsupportedMediaType, "unsupported_media_type", 415),
        (Code::Internal, "internal", 500),
        (Code::Unimplemented, "unimplemented", 501),
        (Code::Unavailable, "unavailable", 503),
        (Code::Timeout, "timeout", 504),
    ];

    #[test]
    fn code_serde_names_match_contract() {
        // ARRANGE
        let expected: Vec<(String, Value)> = CODE_TABLE
            .iter()
            .map(|&(_, name, _)| (format!("\"{name}\""), Value::String(name.to_owned())))
            .collect();

        // ACT
        for ((code, name, _), (raw, value)) in CODE_TABLE.iter().copied().zip(expected) {
            let serialized = serde_json::to_string(&code).expect("serializes code");
            let deserialized: Code =
                serde_json::from_value(value).expect("deserializes known code");
            // ASSERT
            assert_eq!(serialized, raw, "unexpected JSON name for {name}");
            assert_eq!(deserialized, code);
        }
    }

    #[test]
    fn code_serde_rejects_unknown_variant() {
        // ARRANGE
        let value = serde_json::json!("totally_unknown");

        // ACT
        let result = serde_json::from_value::<Code>(value);

        // ASSERT
        assert!(result.is_err(), "unknown error code must be rejected");
    }

    #[test]
    fn code_http_status_matches_exact_table() {
        // ARRANGE
        let expected = CODE_TABLE;

        // ACT
        for (code, name, status) in expected {
            let actual = code.http_status();
            // ASSERT
            assert_eq!(actual, status, "unexpected HTTP status for {name}");
        }
    }

    #[test]
    fn code_from_http_status_maps_known_and_fallback() {
        // ARRANGE
        let known = [
            (400_u16, Code::InvalidRequest),
            (401, Code::Unauthenticated),
            (403, Code::PermissionDenied),
            (404, Code::NotFound),
            (405, Code::MethodNotAllowed),
            (409, Code::Conflict),
            (412, Code::FailedPrecondition),
            (413, Code::RequestTooLarge),
            (415, Code::UnsupportedMediaType),
            (500, Code::Internal),
            (501, Code::Unimplemented),
            (503, Code::Unavailable),
            (504, Code::Timeout),
        ];
        let fallback = [200_u16, 201, 402, 408, 410, 418, 502, 505, 599];

        // ACT
        let mapped: Vec<(u16, Code)> = known
            .iter()
            .copied()
            .map(|(status, _)| (status, Code::from_http_status(status)))
            .collect();
        let fallen_back: Vec<(u16, Code)> = fallback
            .iter()
            .copied()
            .map(|status| (status, Code::from_http_status(status)))
            .collect();

        // ASSERT
        assert_eq!(mapped, known.to_vec());
        for (status, code) in fallen_back {
            assert_eq!(code, Code::Internal, "status {status} should fall back");
        }
    }

    #[test]
    fn error_json_shape_is_exact() {
        // ARRANGE
        let error = ApiError::new(Code::InvalidRequest, "bad config");
        let expected = r#"{"code":"invalid_request","message":"bad config"}"#;

        // ACT
        let serialized = serde_json::to_string(&error).expect("serializes error");
        let parsed: ApiError = serde_json::from_str(expected).expect("deserializes error");

        // ASSERT
        assert_eq!(serialized, expected);
        assert_eq!(parsed, error);
    }

    #[test]
    fn error_constructors_set_code_and_message() {
        // ARRANGE
        let cases = [
            (ApiError::new(Code::Internal, "msg"), Code::Internal),
            (ApiError::invalid_request("msg"), Code::InvalidRequest),
            (ApiError::unauthenticated("msg"), Code::Unauthenticated),
            (ApiError::permission_denied("msg"), Code::PermissionDenied),
            (ApiError::not_found("msg"), Code::NotFound),
            (ApiError::method_not_allowed("msg"), Code::MethodNotAllowed),
            (ApiError::already_exists("msg"), Code::AlreadyExists),
            (ApiError::conflict("msg"), Code::Conflict),
            (
                ApiError::failed_precondition("msg"),
                Code::FailedPrecondition,
            ),
            (ApiError::not_installed("msg"), Code::NotInstalled),
            (ApiError::request_too_large("msg"), Code::RequestTooLarge),
            (
                ApiError::unsupported_media_type("msg"),
                Code::UnsupportedMediaType,
            ),
            (ApiError::unimplemented("msg"), Code::Unimplemented),
            (ApiError::unavailable("msg"), Code::Unavailable),
            (ApiError::timeout("msg"), Code::Timeout),
            (ApiError::internal("msg"), Code::Internal),
        ];

        // ACT
        for (error, expected_code) in cases {
            // ASSERT
            assert_eq!(error.code(), expected_code);
            assert_eq!(error.message(), "msg");
        }
    }

    #[test]
    fn error_display_and_core_error_impl() {
        // ARRANGE
        fn assert_core_error<T: core::error::Error>() {}
        let with_message = ApiError::not_found("missing item");

        // ACT
        assert_core_error::<ApiError>();
        let rendered = with_message.to_string();

        // ASSERT
        assert_eq!(rendered, "missing item");
    }

    #[test]
    fn error_display_empty_message_falls_back_to_code_name() {
        // ARRANGE
        let expected = CODE_TABLE;

        // ACT
        for (code, name, _) in expected {
            let rendered = ApiError::new(code, "").to_string();
            // ASSERT
            assert_eq!(rendered, name, "empty message must render the code name");
        }
    }

    #[test]
    fn crate_root_code_alias_matches_error_module() {
        // ARRANGE
        let code: crate::Code = Code::NotFound;
        let error = ApiError::new(code, "missing");

        // ACT
        let roundtrip = ApiError::new(error.code(), error.message());

        // ASSERT
        assert_eq!(roundtrip, error);
    }

    #[test]
    fn error_module_exposes_error_types() {
        // ARRANGE
        let error = ApiError::new(Code::Internal, "failure");

        // ACT
        let code = error.code();

        // ASSERT
        assert_eq!(code, Code::Internal);
    }
}
