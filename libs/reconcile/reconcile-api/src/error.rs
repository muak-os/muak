//! Structured API errors and their JSON envelope.

use core::fmt;

use reconcile_core::failure::{ValidationError, ValidationErrors};
use reconcile_core::meta::{ResourceVersion, Uid};
use reconcile_core::text::{FieldPath, Reason};
use reconcile_store::failure::StoreError;
use reconcile_store::types::ApplyError;
use serde_json::{Map, Value};
use thiserror::Error;

use crate::error_details;

/// Failure returned by a resource API method.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type lives in the error module"
)]
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ApiError {
    /// Malformed request syntax, envelope shape, content type, query, or limit.
    #[error("{message}")]
    BadRequest {
        /// Human readable description of the rejected request.
        message: String,
    },
    /// Validation or semantic rejection of a resource document or write.
    #[error("{}", InvalidText::new(document.as_deref(), errors))]
    Invalid {
        /// Identity of the document the failures belong to, when known.
        document: Option<String>,
        /// Every field failure reported in one pass.
        errors: ValidationErrors,
    },
    /// Resource missing or API version and collection pair unknown.
    #[error("resource not found")]
    NotFound,
    /// Write precondition conflicts with the stored resource.
    #[error(
        "conflict with stored resource {} at version {}",
        uid.get(),
        resource_version.get()
    )]
    Conflict {
        /// Identifier of the stored resource.
        uid: Uid,
        /// Resource version of the stored resource.
        resource_version: ResourceVersion,
    },
    /// Reserved for future identity and access control checks, never produced yet.
    #[error("forbidden")]
    Forbidden,
    /// Watch `from` is older than retained history or ahead of the store.
    #[error("watch history is no longer available")]
    Gone,
    /// Body size limit exceeded; checked by the transport and the service.
    #[error("request body too large")]
    RequestTooLarge,
    /// Lock poisoning or persistence failure.
    #[error("internal error")]
    Internal,
}

impl ApiError {
    /// Returns the HTTP status code of the error.
    #[must_use = "the status code must be written to the response"]
    pub const fn status_code(&self) -> u16 {
        match *self {
            Self::BadRequest { .. } => 400,
            Self::Invalid { .. } => 422,
            Self::NotFound => 404,
            Self::Conflict { .. } => 409,
            Self::Forbidden => 403,
            Self::Gone => 410,
            Self::RequestTooLarge => 413,
            Self::Internal => 500,
        }
    }

    /// Returns the wire error envelope with `reason`, `message` and optional `details`.
    #[must_use = "the envelope must be serialized"]
    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        object.insert(String::from("reason"), Value::String(self.reason().into()));
        object.insert(String::from("message"), Value::String(self.to_string()));
        if let Some(details) = self.details() {
            object.insert(String::from("details"), details);
        }

        Value::Object(object)
    }

    const fn reason(&self) -> &'static str {
        match *self {
            Self::BadRequest { .. } => "BadRequest",
            Self::Invalid { .. } => "Invalid",
            Self::NotFound => "NotFound",
            Self::Conflict { .. } => "Conflict",
            Self::Forbidden => "Forbidden",
            Self::Gone => "Gone",
            Self::RequestTooLarge => "RequestTooLarge",
            Self::Internal => "Internal",
        }
    }

    fn details(&self) -> Option<Value> {
        match *self {
            Self::Invalid {
                ref document,
                ref errors,
            } => Some(error_details::invalid(document.as_deref(), errors)),
            Self::Conflict {
                uid,
                resource_version,
            } => Some(error_details::conflict(uid, resource_version)),
            Self::BadRequest { .. }
            | Self::NotFound
            | Self::Forbidden
            | Self::Gone
            | Self::RequestTooLarge
            | Self::Internal => None,
        }
    }
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NotFound
            | StoreError::UnknownKind { .. }
            | StoreError::UnknownApiVersion { .. } => Self::NotFound,
            StoreError::Conflict {
                uid,
                resource_version,
            } => Self::Conflict {
                uid,
                resource_version,
            },
            StoreError::Invalid(errors) => Self::Invalid {
                document: None,
                errors,
            },
            StoreError::Duplicate(key) => Self::Invalid {
                document: Some(format!("{} {}", key.kind, key.name)),
                errors: ValidationErrors::from(field_error("name", "Duplicate")),
            },
            StoreError::NoStatusSubresource => Self::Invalid {
                document: None,
                errors: ValidationErrors::from(field_error("status", "no status subresource")),
            },
            StoreError::StaleObservedGeneration { .. } => Self::Invalid {
                document: None,
                errors: ValidationErrors::from(field_error(
                    "observed_generation",
                    "StaleObservedGeneration",
                )),
            },
            StoreError::AheadOfGeneration { .. } => Self::Invalid {
                document: None,
                errors: ValidationErrors::from(field_error(
                    "observed_generation",
                    "AheadOfGeneration",
                )),
            },
            StoreError::InvalidLimit(limit) => Self::BadRequest {
                message: format!("invalid list limit {limit}"),
            },
            StoreError::Gone => Self::Gone,
            StoreError::InvalidSnapshot { .. } | StoreError::Persistence(_) => Self::Internal,
        }
    }
}

impl From<ApplyError> for ApiError {
    fn from(error: ApplyError) -> Self {
        match error {
            ApplyError::UnknownApiVersion { .. } => Self::Invalid {
                document: None,
                errors: ValidationErrors::from(field_error("api_version", "UnknownApiVersion")),
            },
            ApplyError::UnknownKind { .. } => Self::Invalid {
                document: None,
                errors: ValidationErrors::from(field_error("kind", "UnknownKind")),
            },
            ApplyError::Duplicate(key) => Self::Invalid {
                document: Some(format!("{} {}", key.kind, key.name)),
                errors: ValidationErrors::from(field_error("name", "Duplicate")),
            },
            ApplyError::Invalid { document, errors } => Self::Invalid { document, errors },
        }
    }
}

impl From<ValidationErrors> for ApiError {
    fn from(errors: ValidationErrors) -> Self {
        Self::Invalid {
            document: None,
            errors,
        }
    }
}

impl From<ValidationError> for ApiError {
    fn from(error: ValidationError) -> Self {
        Self::from(ValidationErrors::from(error))
    }
}

struct InvalidText<'a> {
    document: Option<&'a str>,
    errors: &'a ValidationErrors,
}

impl<'a> InvalidText<'a> {
    const fn new(document: Option<&'a str>, errors: &'a ValidationErrors) -> Self {
        Self { document, errors }
    }
}

impl fmt::Display for InvalidText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.document {
            Some(document) => write!(f, "{document}: {}", self.errors),
            None => write!(f, "{}", self.errors),
        }
    }
}

/// Builds a validation failure from a static field path and reason.
pub(crate) fn field_error(field: &'static str, reason: &'static str) -> ValidationError {
    ValidationError::new(FieldPath::new(field), Reason::new(reason))
}

#[cfg(test)]
mod tests {
    use reconcile_core::failure::{ValidationError, ValidationErrors};
    use reconcile_core::meta::{ResourceVersion, Uid};
    use reconcile_core::text::{FieldPath, Reason};

    use super::ApiError;

    fn validation() -> ValidationError {
        ValidationError::new(FieldPath::new("value"), Reason::new("Zero"))
    }

    #[test]
    fn display_matches_the_wire_contract() {
        // ARRANGE
        let errors = ValidationErrors::from(validation());
        let cases = [
            (
                ApiError::BadRequest {
                    message: String::from("bad input"),
                },
                "bad input",
            ),
            (
                ApiError::Invalid {
                    document: Some(String::from("Pair pair")),
                    errors: errors.clone(),
                },
                "Pair pair: value: Zero",
            ),
            (
                ApiError::Invalid {
                    document: None,
                    errors,
                },
                "value: Zero",
            ),
            (ApiError::NotFound, "resource not found"),
            (
                ApiError::Conflict {
                    uid: Uid::new(7),
                    resource_version: ResourceVersion::new(3),
                },
                "conflict with stored resource 7 at version 3",
            ),
            (ApiError::Forbidden, "forbidden"),
            (ApiError::Gone, "watch history is no longer available"),
            (ApiError::RequestTooLarge, "request body too large"),
            (ApiError::Internal, "internal error"),
        ];

        for (error, expected) in cases {
            // ACT
            let text = error.to_string();

            // ASSERT
            assert_eq!(text, expected);
        }
    }
}
