//! Configuration document and history wire types.

use serde::{Deserialize, Serialize};

/// Configuration document payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    /// Configuration text.
    pub config: String,
}

/// One configuration change history entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// Unix timestamp of the change.
    pub timestamp: i64,
    /// Update identifier associated with the change.
    pub update_id: String,
    /// Author fingerprint of the change.
    pub author: String,
    /// Kind of configuration change.
    pub change_kind: String,
    /// Reason recorded for the change.
    pub reason: String,
}

/// Configuration change history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    /// History entries ordered by the server.
    pub entries: Vec<HistoryEntry>,
}

/// One rollback history entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollbackEntry {
    /// Update identifier that was rolled back.
    pub update_id: String,
    /// Version that failed and triggered the rollback.
    pub failed_version: String,
    /// Reason recorded for the rollback.
    pub reason: String,
    /// Unix timestamp when the rollback completed.
    pub rolled_back_at: i64,
}

/// Rollback history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rollback {
    /// Rollback entries ordered by the server.
    pub entries: Vec<RollbackEntry>,
}
