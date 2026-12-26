//! Disk inventory and disk wipe wire types.

use serde::{Deserialize, Serialize};

/// Partition entry of a disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Partition {
    /// Partition number.
    pub number: u32,
    /// First sector of the partition.
    pub start_sector: u64,
    /// Partition size in bytes.
    pub size_bytes: u64,
    /// Partition name.
    pub name: String,
    /// Device path of the partition.
    pub path: String,
    /// Filesystem type, if detected.
    pub fstype: String,
    /// GPT partition name, if present.
    pub gpt_name: String,
    /// Mount point, if mounted.
    pub mount_point: String,
    /// Whether the partition is currently in use.
    pub in_use: bool,
}

/// Disk inventory entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    /// Kernel disk name.
    pub name: String,
    /// Device path of the disk.
    pub path: String,
    /// Disk size in bytes.
    pub size_bytes: u64,
    /// Disk model string.
    pub model: String,
    /// Whether the disk is removable.
    pub removable: bool,
    /// Whether the disk is read-only.
    pub read_only: bool,
    /// Partitions on the disk.
    pub partitions: Vec<Partition>,
    /// Disk serial number.
    pub serial: String,
    /// World-wide identifier.
    pub wwid: String,
    /// Bus path of the disk.
    pub bus_path: String,
    /// Subsystem name of the disk.
    pub subsystem: String,
    /// Whether the disk reports rotational media.
    pub rotational: bool,
    /// Whether the disk is an optical drive.
    pub cdrom: bool,
    /// Stable device symlinks.
    pub symlinks: Vec<String>,
    /// Whether the disk hosts the running system.
    pub is_system: bool,
}

/// List of detected disks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// Detected disks.
    pub disks: Vec<Info>,
}

/// Disk wipe method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Fast wipe discarding data.
    Fast,
    /// Zero fill wipe.
    Zeroes,
}

/// Request to preview or execute a disk wipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WipeRequest {
    /// Target disk path or name.
    pub disk: String,
    /// Wipe method to use.
    pub method: Method,
    /// Whether to drop the partition table after wiping.
    #[serde(default)]
    pub drop_partition: bool,
    /// Whether wiping the system disk is allowed.
    #[serde(default)]
    pub allow_system_disk: bool,
}

/// One preflight check result for a disk wipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightCheck {
    /// Check name.
    pub name: String,
    /// Whether the check passed.
    pub passed: bool,
    /// Human-readable check detail.
    pub detail: String,
}

/// Result of previewing a disk wipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WipePreview {
    /// Summary of the wipe that would run.
    pub message: String,
    /// Resolved target disk, when found.
    pub disk: Option<Info>,
    /// Preflight checks evaluated for the disk.
    pub checks: Vec<PreflightCheck>,
}

/// Result of executing a disk wipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WipeResult {
    /// Human-readable result summary.
    pub message: String,
}
