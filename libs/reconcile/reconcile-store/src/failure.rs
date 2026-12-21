//! Error and persistence failure types for the dynamic resource store.

use core::fmt;

use reconcile_core::failure::ValidationErrors;
use reconcile_core::meta::{Generation, ResourceKey, ResourceVersion, Uid};

/// Failure reported by a persistence callback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistError {
    /// Human readable failure description.
    pub message: String,
}

impl PersistError {
    /// Builds a persistence failure from a message.
    #[must_use = "the error must be returned to the caller"]
    pub fn new<M: Into<String>>(message: M) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for PersistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "persistence failed: {}", self.message)
    }
}

impl core::error::Error for PersistError {}

/// Failure returned by store operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The requested resource does not exist.
    NotFound,
    /// A uid or resource version precondition did not match the stored metadata.
    Conflict {
        /// Current stored uid.
        uid: Uid,
        /// Current stored resource version.
        resource_version: ResourceVersion,
    },
    /// Resource validation failed.
    Invalid(ValidationErrors),
    /// The same resource key appeared twice in one apply batch.
    Duplicate(ResourceKey),
    /// The kind is not registered under the given API version.
    UnknownKind {
        /// API version from the request.
        api_version: String,
        /// Kind or collection alias from the request.
        kind: String,
    },
    /// No definition is registered for the given API version.
    UnknownApiVersion {
        /// API version from the request.
        api_version: String,
    },
    /// A status update targeted a kind without a status subresource.
    NoStatusSubresource,
    /// The observed generation is behind the stored observed generation.
    StaleObservedGeneration {
        /// Currently stored observed generation.
        stored: Generation,
        /// Requested observed generation.
        requested: Generation,
    },
    /// The observed generation is ahead of the stored spec generation.
    AheadOfGeneration {
        /// Current stored spec generation.
        generation: Generation,
        /// Requested observed generation.
        requested: Generation,
    },
    /// A list limit was zero or above the configured maximum.
    InvalidLimit(usize),
    /// A watch start version is unavailable or in the future.
    Gone,
    /// A persisted snapshot entry is structurally or semantically invalid.
    InvalidSnapshot {
        /// Resource or entry context.
        context: String,
        /// Failure description.
        message: String,
    },
    /// The persistence callback rejected the next snapshot.
    Persistence(PersistError),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::NotFound => f.write_str("resource not found"),
            Self::Conflict {
                uid,
                resource_version,
            } => write!(
                f,
                "resource conflict for uid {} at resource version {}",
                uid.get(),
                resource_version.get()
            ),
            Self::Invalid(ref errors) => write!(f, "invalid resource: {errors}"),
            Self::Duplicate(ref key) => write!(
                f,
                "duplicate resource {}/{} {}",
                key.api_version, key.kind, key.name
            ),
            Self::UnknownKind {
                ref api_version,
                ref kind,
            } => write!(f, "unknown kind {api_version}/{kind}"),
            Self::UnknownApiVersion { ref api_version } => {
                write!(f, "unknown api version {api_version}")
            }
            Self::NoStatusSubresource => f.write_str("no status subresource"),
            Self::StaleObservedGeneration { stored, requested } => write!(
                f,
                "observed generation {} is behind stored generation {}",
                requested.get(),
                stored.get()
            ),
            Self::AheadOfGeneration {
                generation,
                requested,
            } => write!(
                f,
                "observed generation {} is ahead of generation {}",
                requested.get(),
                generation.get()
            ),
            Self::InvalidLimit(limit) => write!(f, "invalid list limit {limit}"),
            Self::Gone => f.write_str("watch resource version is no longer available"),
            Self::InvalidSnapshot {
                ref context,
                ref message,
            } => write!(f, "invalid snapshot entry {context}: {message}"),
            Self::Persistence(ref error) => write!(f, "{error}"),
        }
    }
}

impl core::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match *self {
            Self::Invalid(ref errors) => Some(errors),
            Self::Persistence(ref error) => Some(error),
            Self::NotFound
            | Self::Conflict { .. }
            | Self::Duplicate(_)
            | Self::UnknownKind { .. }
            | Self::UnknownApiVersion { .. }
            | Self::NoStatusSubresource
            | Self::StaleObservedGeneration { .. }
            | Self::AheadOfGeneration { .. }
            | Self::InvalidLimit(_)
            | Self::Gone
            | Self::InvalidSnapshot { .. } => None,
        }
    }
}
