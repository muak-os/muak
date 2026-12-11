//! Transport failures returned by the resource API.

use core::fmt;

use reconcile_core::text::{FieldPath, Reason};
use reconcile_store::errors::StoreError;

/// Failure returned by a [`ResourceService`](crate::api::ResourceService) call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiError {
    /// The write precondition no longer matches the stored resource.
    Conflict,
    /// The caller is not allowed to perform the operation.
    Forbidden,
    /// The service failed for an internal reason.
    Internal,
    /// A field failed validation.
    Invalid {
        /// Field the failure points at.
        field: FieldPath,
        /// Short reason code.
        reason: Reason,
    },
    /// No resource exists under the requested key.
    NotFound,
}

impl ApiError {
    /// Returns the stable error code used on the wire.
    #[must_use = "callers need the error code"]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Conflict => "conflict",
            Self::Forbidden => "forbidden",
            Self::Internal => "internal",
            Self::Invalid { .. } => "invalid",
            Self::NotFound => "not-found",
        }
    }
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Conflict => Self::Conflict,
            StoreError::NotFound => Self::NotFound,
            StoreError::Invalid { field, reason } => Self::Invalid { field, reason },
            StoreError::Duplicate => Self::Invalid {
                field: FieldPath::new("name"),
                reason: Reason::new("Duplicate"),
            },
            StoreError::TypeMismatch => Self::Internal,
        }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Conflict => f.write_str("resource version or uid conflict"),
            Self::Forbidden => f.write_str("operation is forbidden"),
            Self::Internal => f.write_str("internal service error"),
            Self::Invalid { field, reason } => write!(f, "{field}: {reason}"),
            Self::NotFound => f.write_str("resource not found"),
        }
    }
}

impl core::error::Error for ApiError {}
