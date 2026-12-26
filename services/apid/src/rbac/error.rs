//! Error types for RBAC operations.

use api::error::{ApiError, Code};
use config::permission::Permission;
use thiserror::Error;

/// Errors that can occur during RBAC access checks.
#[expect(
    clippy::module_name_repetitions,
    reason = "public error type name intentionally ends with Error"
)]
#[derive(Debug, Error)]
pub enum RbacError {
    /// Client certificate is required but not provided.
    #[error("client certificate required")]
    Unauthenticated,

    /// Client certificate has been revoked.
    #[error("certificate has been revoked")]
    CertificateRevoked,

    /// Certificate fingerprint not found in authorized users.
    #[error("certificate not authorized")]
    UnknownCertificate,

    /// User lacks the required permission.
    #[error("permission denied: requires {required}")]
    PermissionDenied {
        /// The permission that was required.
        required: Permission,
    },

    /// Auth state could not be loaded.
    #[error("auth state unavailable")]
    Internal,
}

impl RbacError {
    /// Converts this RBAC error into an HTTP API error.
    #[must_use = "callers need the mapped API error to build the response"]
    pub(crate) fn into_api_error(self) -> ApiError {
        let message = self.to_string();
        let code = match self {
            Self::Unauthenticated => Code::Unauthenticated,
            Self::CertificateRevoked | Self::UnknownCertificate | Self::PermissionDenied { .. } => {
                Code::PermissionDenied
            }
            Self::Internal => Code::Internal,
        };

        ApiError::new(code, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_error_mapping_preserves_code() {
        // ARRANGE
        let cases = [
            (RbacError::Unauthenticated, Code::Unauthenticated),
            (RbacError::CertificateRevoked, Code::PermissionDenied),
            (RbacError::UnknownCertificate, Code::PermissionDenied),
            (
                RbacError::PermissionDenied {
                    required: Permission::VmRead,
                },
                Code::PermissionDenied,
            ),
            (RbacError::Internal, Code::Internal),
        ];

        // ACT & ASSERT
        for (error, expected) in cases {
            assert_eq!(error.into_api_error().code(), expected);
        }
    }

    #[test]
    fn error_messages() {
        // ASSERT
        assert_eq!(
            RbacError::Unauthenticated.to_string(),
            "client certificate required"
        );
        assert_eq!(
            RbacError::PermissionDenied {
                required: Permission::VmCreate
            }
            .to_string(),
            "permission denied: requires vm:create"
        );
    }
}
