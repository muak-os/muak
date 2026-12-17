//! Structured API errors and their JSON envelope.

use core::fmt;

use reconcile_core::definition::{ValidationError, ValidationErrors};
use reconcile_core::meta::{ResourceVersion, Uid};
use reconcile_core::text::{FieldPath, Reason};
use reconcile_store::errors::StoreError;
use serde_json::{Map, Value};

/// Failure returned by a resource API handler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiError {
    /// Malformed JSON syntax, wrong request envelope, unknown parameter, or bad number.
    BadRequest {
        /// Human readable description of the rejected request.
        message: String,
    },
    /// Kind JSON decoding or validation rejected a document.
    Invalid {
        /// Identity of the document the failures belong to, when known.
        document: Option<String>,
        /// Every field failure reported in one pass.
        errors: ValidationErrors,
    },
    /// Resource missing or `(api_version, plural)` unknown.
    NotFound,
    /// Write precondition conflicts with the stored resource.
    Conflict {
        /// Identifier of the stored resource.
        uid: Uid,
        /// Resource version of the stored resource.
        resource_version: ResourceVersion,
    },
    /// Reserved for the future identity and ACL step, never produced yet.
    Forbidden,
    /// Watch `from` is older than retained history or ahead of the store.
    Gone,
    /// Body size limit exceeded; checked by the transport and the service.
    RequestTooLarge,
    /// Store poisoning, type mismatch, or encoding mismatch.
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
        object.insert("reason".to_owned(), Value::String(self.reason().to_owned()));
        object.insert("message".to_owned(), Value::String(self.to_string()));
        if let Some(details) = self.details() {
            object.insert("details".to_owned(), details);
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
            } => Some(invalid_details(document.as_deref(), errors)),
            Self::Conflict {
                uid,
                resource_version,
            } => Some(conflict_details(uid, resource_version)),
            Self::BadRequest { .. }
            | Self::NotFound
            | Self::Forbidden
            | Self::Gone
            | Self::RequestTooLarge
            | Self::Internal => None,
        }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::BadRequest { ref message } => f.write_str(message),
            Self::Invalid {
                ref document,
                ref errors,
            } => match document.as_deref() {
                Some(document) => write!(f, "{document}: {errors}"),
                None => write!(f, "{errors}"),
            },
            Self::NotFound => f.write_str("resource not found"),
            Self::Conflict {
                uid,
                resource_version,
            } => write!(
                f,
                "conflict with stored resource {} at version {}",
                uid.get(),
                resource_version.get()
            ),
            Self::Forbidden => f.write_str("forbidden"),
            Self::Gone => f.write_str("watch history is no longer available"),
            Self::RequestTooLarge => f.write_str("request body too large"),
            Self::Internal => f.write_str("internal error"),
        }
    }
}

impl core::error::Error for ApiError {}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Conflict {
                uid,
                resource_version,
            } => Self::Conflict {
                uid,
                resource_version,
            },
            StoreError::NotFound => Self::NotFound,
            StoreError::Invalid(errors) => Self::Invalid {
                document: None,
                errors,
            },
            StoreError::Duplicate => Self::Invalid {
                document: None,
                errors: ValidationErrors::from(field_error("name", "Duplicate")),
            },
            StoreError::TypeMismatch | StoreError::Poisoned => Self::Internal,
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

/// Builds a validation failure from a static field path and reason.
pub(crate) const fn field_error(field: &'static str, reason: &'static str) -> ValidationError {
    ValidationError::new(FieldPath::new(field), Reason::new(reason))
}

fn invalid_details(document: Option<&str>, errors: &ValidationErrors) -> Value {
    let mut details = Map::new();
    if let Some(document) = document {
        details.insert("document".to_owned(), Value::String(document.to_owned()));
    }
    let list = errors.iter().map(error_entry).collect();
    details.insert("errors".to_owned(), Value::Array(list));

    Value::Object(details)
}

fn error_entry(error: &ValidationError) -> Value {
    let mut entry = Map::new();
    entry.insert(
        "field".to_owned(),
        Value::String(error.field.as_str().to_owned()),
    );
    entry.insert(
        "reason".to_owned(),
        Value::String(error.reason.as_str().to_owned()),
    );

    Value::Object(entry)
}

fn conflict_details(uid: Uid, resource_version: ResourceVersion) -> Value {
    let mut details = Map::new();
    details.insert("uid".to_owned(), Value::from(uid.get()));
    details.insert(
        "resource_version".to_owned(),
        Value::from(resource_version.get()),
    );

    Value::Object(details)
}
