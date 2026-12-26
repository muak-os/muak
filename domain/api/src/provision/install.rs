//! Install planning, install request, and install stream event types.

use serde::{Deserialize, Serialize};

/// One partition planned during install preflight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedPartition {
    /// Target disk name.
    pub disk: String,
    /// Partition role.
    pub role: String,
    /// Partition name.
    pub name: String,
    /// Partition size in bytes.
    pub size_bytes: u64,
    /// Whether the partition fills the remaining disk space.
    pub fill: bool,
}

/// Install plan returned by preflight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// Resolved system disk, when detected.
    pub system_disk: Option<super::disks::Info>,
    /// Whether install will wipe the system disk.
    pub wipe: bool,
    /// Planned partitions.
    pub partitions: Vec<PlannedPartition>,
}

/// Request to plan an install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanRequest {
    /// Configuration text.
    pub config: String,
    /// Whether to force planning despite warnings.
    #[serde(default)]
    pub force: bool,
    /// Whether the system disk may be modified.
    #[serde(default)]
    pub allow_system_disk: bool,
}

/// Request to execute an install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Whether to force install despite warnings.
    #[serde(default)]
    pub force: bool,
    /// Configuration text.
    pub config: String,
    /// PEM-encoded certificate signing request.
    pub csr: String,
    /// Whether the system disk may be modified.
    #[serde(default)]
    pub allow_system_disk: bool,
}

/// Event emitted on the install progress stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// Human-readable progress message.
    Message {
        /// Progress message text.
        message: String,
    },
    /// Install completed with issued credentials.
    Completed {
        /// PEM-encoded CA certificate.
        ca_pem: String,
        /// PEM-encoded client certificate.
        client_cert_pem: String,
        /// Server name covered by the certificates.
        server_name: String,
    },
    /// Install failed.
    Failed {
        /// Structured failure error.
        error: crate::error::ApiError,
    },
}
