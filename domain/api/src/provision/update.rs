//! Update prepare request, progress events, and update status types.

use serde::{Deserialize, Serialize};

/// Request to prepare an update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareRequest {
    /// Target version to prepare.
    pub version: String,
    /// Optional configuration override text.
    #[serde(default)]
    pub config: Option<String>,
    /// Whether to force preparation despite warnings.
    #[serde(default)]
    pub force: bool,
    /// Whether to prepare from offline artifacts.
    #[serde(default)]
    pub offline: bool,
}

/// State of a node during update preparation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeState {
    /// State not specified.
    Unspecified,
    /// Node work started.
    Started,
    /// Node work completed.
    Completed,
    /// Node work failed.
    Failed,
}

/// Event emitted on the update prepare progress stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PrepareEvent {
    /// Human-readable progress message.
    Message {
        /// Progress message text.
        message: String,
    },
    /// A preparation stage started.
    StageStarted {
        /// Stage label.
        label: String,
    },
    /// A preparation stage completed.
    StageCompleted {
        /// Stage label.
        label: String,
    },
    /// Artifact sizing information became available.
    Sized {
        /// Number of artifacts.
        artifacts: u32,
        /// Total bytes, when known.
        bytes: Option<u64>,
    },
    /// A preparation node changed state.
    Node {
        /// Node name.
        node: String,
        /// Node state.
        state: NodeState,
    },
    /// Detail note for a node or the overall preparation.
    Note {
        /// Optional node name.
        node: Option<String>,
        /// Note text.
        message: String,
        /// Whether this is a detail note.
        detail: bool,
    },
    /// Byte progress for one artifact.
    ArtifactBytes {
        /// Zero-based artifact index.
        artifact_index: u32,
        /// Bytes processed so far.
        current: u64,
    },
    /// System is already at the requested version.
    AlreadyCurrent {
        /// Human-readable status message.
        message: String,
    },
    /// Update was prepared successfully.
    Prepared {
        /// Identifier of the prepared update.
        update_id: String,
    },
    /// Update preparation failed.
    Failed {
        /// Structured failure error.
        error: crate::error::ApiError,
    },
}

/// Status of an update identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// No preparation state is known for the identifier.
    Unknown,
    /// Update is prepared or in progress.
    Pending,
    /// Update was committed.
    Committed,
    /// Update was rolled back.
    RolledBack,
}

/// Current state of an update identifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Update status.
    pub status: Status,
    /// Optional reason, for example for a rollback.
    pub reason: Option<String>,
}
