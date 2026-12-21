//! Request, response, precondition, and borrowed view types for the store API.

use reconcile_core::failure::ValidationErrors;
use reconcile_core::meta::{Meta, Resource, ResourceKey, ResourceVersion, Uid};
use reconcile_core::name::Name;
use serde_json::Value;

/// Maximum number of finalizers allowed on one resource.
pub const MAX_FINALIZERS: usize = 8;

/// Maximum number of resources returned by one list call.
pub const MAX_LIST_LIMIT: usize = 1000;

/// Borrowed identity of a mutation target resource.
#[derive(Clone, Copy, Debug)]
pub struct ResourceTarget<'a> {
    /// Target API version.
    pub api_version: &'a str,
    /// Target canonical kind.
    pub kind: &'a str,
    /// Target validated resource name.
    pub name: &'a Name,
}

impl<'a> ResourceTarget<'a> {
    /// Builds a mutation target from borrowed identity parts.
    #[must_use = "the target must be passed to a mutation"]
    pub const fn new(api_version: &'a str, kind: &'a str, name: &'a Name) -> Self {
        Self {
            api_version,
            kind,
            name,
        }
    }
}

/// Optimistic concurrency pins checked before a mutation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Precondition {
    /// Expected resource uid when pinned.
    pub uid: Option<Uid>,
    /// Expected resource version when pinned.
    pub resource_version: Option<ResourceVersion>,
}

impl Precondition {
    /// Builds a precondition from optional uid and resource version pins.
    #[must_use = "the precondition must be passed to a mutation"]
    pub const fn new(uid: Option<Uid>, resource_version: Option<ResourceVersion>) -> Self {
        Self {
            uid,
            resource_version,
        }
    }
}

/// Borrowed raw resource document accepted by the apply boundary before resolution.
#[derive(Clone, Copy, Debug)]
pub struct ApplyInput<'a> {
    /// Requested API version.
    pub api_version: &'a str,
    /// Requested kind.
    pub kind: &'a str,
    /// Raw resource name before base validation.
    pub name: &'a str,
    /// Raw spec before schema validation and defaulting.
    pub spec: &'a Value,
}

/// Outcome of an apply batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyResult {
    /// Created resource keys in input order.
    pub created: Vec<ResourceKey>,
    /// Existing resource keys in input order, including no-op updates.
    pub updated: Vec<ResourceKey>,
    /// Store resource version after the batch committed.
    pub resource_version: ResourceVersion,
}

/// Failure reported when validating apply documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyError {
    /// No definition is registered for the given API version.
    UnknownApiVersion {
        /// API version from the request.
        api_version: String,
    },
    /// The kind is not registered under the given API version.
    UnknownKind {
        /// API version from the request.
        api_version: String,
        /// Kind or collection alias from the request.
        kind: String,
    },
    /// The same canonical resource key appeared twice in one batch.
    Duplicate(ResourceKey),
    /// Name or spec validation failed with optional document context.
    Invalid {
        /// Identity of the document the failures belong to, when known.
        document: Option<String>,
        /// Every field failure reported in one pass.
        errors: ValidationErrors,
    },
}

/// Resource document that passed resolution, name validation, and spec defaulting.
#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedDocument {
    /// Canonical resource key of the validated document.
    pub(crate) key: ResourceKey,
    /// Validated and defaulted resource spec.
    pub(crate) spec: Value,
    /// Whether the kind declares a status subresource.
    pub(crate) has_status: bool,
}

/// Outcome of a finalizer update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinalizerResult {
    /// Identity of the updated resource.
    pub key: ResourceKey,
    /// Resource version of the update or deletion event.
    pub resource_version: ResourceVersion,
    /// Whether the finalizer update removed the resource.
    pub deleted: bool,
}

/// Outcome of a delete request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteResult {
    /// Identity of the targeted resource.
    pub key: ResourceKey,
    /// Resource version of the delete event or current stored version.
    pub resource_version: ResourceVersion,
    /// Whether this call removed the resource from the store.
    pub deleted: bool,
}

/// Owned resource identity and contents used in watch events.
#[derive(Clone, Debug, PartialEq)]
pub struct ResourceSnapshot {
    /// Resource identity.
    pub key: ResourceKey,
    /// Stored metadata, spec, and status.
    pub resource: Resource,
}

impl ResourceSnapshot {
    /// Returns the metadata stored on the resource.
    #[must_use = "callers need the metadata"]
    pub const fn meta(&self) -> &Meta {
        &self.resource.meta
    }
}

/// Borrowed resource identity and contents returned by get and list.
#[derive(Clone, Copy, Debug)]
pub struct ResourceView<'a> {
    /// Borrowed resource identity.
    pub key: &'a ResourceKey,
    /// Borrowed stored resource.
    pub resource: &'a Resource,
}

impl ResourceView<'_> {
    /// Clones the borrowed view into an owned snapshot.
    #[must_use = "the owned snapshot must be stored or inspected"]
    pub fn to_snapshot(self) -> ResourceSnapshot {
        ResourceSnapshot {
            key: self.key.clone(),
            resource: self.resource.clone(),
        }
    }
}

/// Paged list result borrowing resources from the store.
#[derive(Clone, Debug)]
pub struct ListResult<'a> {
    /// Resources sorted by name byte order.
    pub items: Vec<ResourceView<'a>>,
    /// Global store resource version at list time.
    pub resource_version: ResourceVersion,
    /// Name of the last returned item when more items remain.
    pub continue_token: Option<Name>,
}
