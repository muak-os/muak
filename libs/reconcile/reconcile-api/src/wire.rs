//! JSON request and response types for the resource API.

use reconcile_core::key::Key;
use reconcile_core::meta::{ResourceVersion, Uid};
use reconcile_store::store::{ApplyResult, Precondition};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::errors::ApiError;

/// Desired resource document supplied by a client.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DocumentJson {
    /// API version the document is written against.
    pub api_version: String,
    /// Kind of the resource.
    pub kind: String,
    /// Name of the resource.
    pub name: String,
    /// JSON encoded spec.
    pub spec: Value,
}

/// Reference to the owner of a resource.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct OwnerRefJson {
    /// Identifier of the owner.
    pub uid: u64,
    /// Kind of the owner.
    pub kind: String,
    /// Name of the owner.
    pub name: String,
}

/// Stored resource as returned by the API.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResourceJson {
    /// API version the resource is registered under.
    pub api_version: String,
    /// Namespace the resource lives in.
    pub namespace: String,
    /// Kind of the resource.
    pub kind: String,
    /// Name of the resource.
    pub name: String,
    /// Stable identifier assigned by the store.
    pub uid: u64,
    /// Spec generation.
    pub generation: u64,
    /// Store version.
    pub resource_version: u64,
    /// Generation the last status write described.
    pub observed_generation: u64,
    /// Set when deletion started.
    pub deletion_timestamp: Option<u64>,
    /// Finalizers that must run before deletion.
    pub finalizers: Vec<String>,
    /// Owners of the resource.
    pub owner_refs: Vec<OwnerRefJson>,
    /// Creation timestamp.
    pub created_at: u64,
    /// Last update timestamp.
    pub updated_at: u64,
    /// JSON encoded spec.
    pub spec: Value,
    /// JSON encoded status.
    pub status: Value,
}

/// Identity of a resource in an apply result.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct KeyJson {
    /// Namespace the resource lives in.
    pub namespace: String,
    /// Kind of the resource.
    pub kind: String,
    /// Name of the resource.
    pub name: String,
}

/// Action a controller planned for a resource.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ActionSummaryJson {
    /// Action that was planned.
    pub action: String,
    /// Value the action carries.
    pub value: String,
}

/// Effect a controller applied to the host.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EffectSummaryJson {
    /// Kind of the effect.
    pub kind: String,
}

/// Outcome of one reconciliation run.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JournalOutcomeJson {
    /// The resource converged with no further work.
    Done,
    /// The resource must be reconciled again after a delay.
    Requeue,
    /// The reconciliation failed and must be retried.
    Retry,
    /// The reconciliation failed permanently.
    Terminal,
    /// The resource is blocked until an external condition clears.
    Blocked,
}

/// Journal record of one reconciliation of a resource.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JournalRecordJson {
    /// Identifier of the reconciliation run.
    pub reconcile_id: u64,
    /// Controller that ran the reconciliation.
    pub controller: String,
    /// Resource the reconciliation handled.
    pub key: KeyJson,
    /// Generation the controller read.
    pub generation: u64,
    /// Generation the status write described.
    pub observed_generation: u64,
    /// Outcome of the reconciliation.
    pub outcome: JournalOutcomeJson,
    /// Human-readable reason, retry class, or delay; `None` when done.
    #[serde(default)]
    pub detail: Option<String>,
    /// Duration of the reconciliation in milliseconds.
    pub duration_ms: u64,
    /// Actions the controller planned.
    pub actions: Vec<ActionSummaryJson>,
    /// Effects the controller applied.
    pub effects: Vec<EffectSummaryJson>,
}

/// Write precondition sent by a client.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PreconditionJson {
    /// Resource identifier the write is pinned to.
    pub uid: Option<u64>,
    /// Resource version the write is pinned to.
    pub resource_version: Option<u64>,
}

/// Status write sent by a controller.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StatusUpdateJson {
    /// Generation the controller observed before writing the status.
    pub observed_generation: u64,
    /// JSON encoded status.
    pub status: Value,
}

/// Outcome of an apply request.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ApplyResultJson {
    /// Keys created by the apply.
    pub created: Vec<KeyJson>,
    /// Keys whose spec changed.
    pub updated: Vec<KeyJson>,
    /// Keys deleted by the apply.
    pub deleted: Vec<KeyJson>,
    /// Global resource version after the apply.
    pub resource_version: u64,
}

/// Version written by a request that returns a resource version.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionJson {
    /// Version the store assigned to the write.
    pub resource_version: u64,
}

/// Finalizer mutation request.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FinalizerJson {
    /// Finalizer name to add or remove.
    pub finalizer: String,
    /// Precondition the mutation is pinned to.
    pub precondition: PreconditionJson,
}

/// Error returned by the API.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ApiErrorJson {
    /// Stable error code.
    pub code: String,
    /// Human readable message.
    pub message: String,
    /// Field the failure points at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// Short reason code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Event streamed by a watch request.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum WatchEventJson {
    /// A resource was added.
    Added {
        /// Resource that was added.
        resource: Box<ResourceJson>,
    },
    /// A resource was modified.
    Modified {
        /// View before the change.
        old: Box<ResourceJson>,
        /// View after the change.
        new: Box<ResourceJson>,
    },
    /// A resource was deleted.
    Deleted {
        /// Resource that was deleted.
        resource: Box<ResourceJson>,
    },
    /// Version marker without a payload.
    Bookmark {
        /// Resource version the marker carries.
        version: u64,
    },
    /// The watcher must reread the current state.
    Resync,
}

impl From<&Key> for KeyJson {
    fn from(key: &Key) -> Self {
        Self {
            namespace: key.namespace.as_str().to_owned(),
            kind: key.kind.as_str().to_owned(),
            name: key.name.as_str().to_owned(),
        }
    }
}

impl From<Precondition> for PreconditionJson {
    fn from(precondition: Precondition) -> Self {
        Self {
            uid: precondition.uid.map(Uid::get),
            resource_version: precondition.resource_version.map(ResourceVersion::get),
        }
    }
}

impl From<PreconditionJson> for Precondition {
    fn from(value: PreconditionJson) -> Self {
        Self {
            uid: value.uid.map(Uid::new),
            resource_version: value.resource_version.map(ResourceVersion::new),
        }
    }
}

impl From<ResourceVersion> for VersionJson {
    fn from(version: ResourceVersion) -> Self {
        Self {
            resource_version: version.get(),
        }
    }
}

impl From<ApplyResult> for ApplyResultJson {
    fn from(result: ApplyResult) -> Self {
        Self {
            created: result.created.iter().map(KeyJson::from).collect(),
            updated: result.updated.iter().map(KeyJson::from).collect(),
            deleted: result.deleted.iter().map(KeyJson::from).collect(),
            resource_version: result.generation,
        }
    }
}

impl From<ApiError> for ApiErrorJson {
    fn from(error: ApiError) -> Self {
        let (field, reason) = match error {
            ApiError::Invalid { field, reason } => {
                (Some(field.to_string()), Some(reason.to_string()))
            }
            ApiError::Conflict | ApiError::Forbidden | ApiError::Internal | ApiError::NotFound => {
                (None, None)
            }
        };

        Self {
            code: error.code().to_owned(),
            message: error.to_string(),
            field,
            reason,
        }
    }
}
