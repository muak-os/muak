//! Store failures returned to callers.

use core::fmt;

use reconcile_core::definition::{ValidationError, ValidationErrors};
use reconcile_core::meta::{ResourceVersion, Uid};
use reconcile_core::text::{FieldPath, Reason};

/// Failure returned by a [`Store`](crate::store::Store) operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The write is rejected because the precondition is stale, the resource is terminating, or the finalizer set is full.
    Conflict {
        /// Identifier of the stored resource that conflicts with the write.
        uid: Uid,
        /// Resource version of the stored resource that conflicts with the write.
        resource_version: ResourceVersion,
    },
    /// No resource exists under the requested key.
    NotFound,
    /// One or more fields failed validation.
    Invalid(ValidationErrors),
    /// The same document was supplied more than once.
    Duplicate,
    /// A type-erased spec or status does not match the resource kind.
    TypeMismatch,
    /// The store lock was poisoned by a panic and must be treated as unusable.
    Poisoned,
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Conflict {
                uid,
                resource_version,
            } => write!(
                f,
                "conflict with stored resource {} at version {}",
                uid.get(),
                resource_version.get()
            ),
            Self::NotFound => f.write_str("resource not found"),
            Self::Invalid(ref errors) => write!(f, "{errors}"),
            Self::Duplicate => f.write_str("duplicate resource"),
            Self::TypeMismatch => f.write_str("spec or status type mismatch"),
            Self::Poisoned => f.write_str("store lock poisoned"),
        }
    }
}

impl core::error::Error for StoreError {}

impl From<ValidationErrors> for StoreError {
    fn from(errors: ValidationErrors) -> Self {
        Self::Invalid(errors)
    }
}

impl From<ValidationError> for StoreError {
    fn from(error: ValidationError) -> Self {
        Self::Invalid(error.into())
    }
}

/// Builds an invalid error carrying a single static field and reason.
pub(crate) fn invalid(field: &'static str, reason: &'static str) -> StoreError {
    StoreError::Invalid(ValidationError::new(FieldPath::new(field), Reason::new(reason)).into())
}
