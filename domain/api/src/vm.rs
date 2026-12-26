//! Virtual machine configuration, state, and request/response wire types.

use serde::{Deserialize, Serialize};

/// Hypervisor backend for a virtual machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(i32)]
pub enum Hypervisor {
    /// Hypervisor not specified.
    Unspecified = 0,
    /// Firecracker backend.
    Firecracker = 1,
    /// Cloud Hypervisor backend.
    CloudHypervisor = 2,
    /// QEMU backend.
    Qemu = 3,
}

impl TryFrom<i32> for Hypervisor {
    type Error = i32;

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Unspecified),
            1 => Ok(Self::Firecracker),
            2 => Ok(Self::CloudHypervisor),
            3 => Ok(Self::Qemu),
            other => Err(other),
        }
    }
}

impl From<Hypervisor> for i32 {
    fn from(value: Hypervisor) -> Self {
        match value {
            Hypervisor::Unspecified => 0,
            Hypervisor::Firecracker => 1,
            Hypervisor::CloudHypervisor => 2,
            Hypervisor::Qemu => 3,
        }
    }
}

/// Lifecycle state of a virtual machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(i32)]
pub enum State {
    /// State not specified.
    Unspecified = 0,
    /// VM was created but not started.
    Created = 1,
    /// VM is starting.
    Starting = 2,
    /// VM is running.
    Running = 3,
    /// VM is stopping.
    Stopping = 4,
    /// VM is stopped.
    Stopped = 5,
    /// VM failed.
    Failed = 6,
}

impl TryFrom<i32> for State {
    type Error = i32;

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Unspecified),
            1 => Ok(Self::Created),
            2 => Ok(Self::Starting),
            3 => Ok(Self::Running),
            4 => Ok(Self::Stopping),
            5 => Ok(Self::Stopped),
            6 => Ok(Self::Failed),
            other => Err(other),
        }
    }
}

impl From<State> for i32 {
    fn from(value: State) -> Self {
        match value {
            State::Unspecified => 0,
            State::Created => 1,
            State::Starting => 2,
            State::Running => 3,
            State::Stopping => 4,
            State::Stopped => 5,
            State::Failed => 6,
        }
    }
}

/// Disk attachment for a virtual machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disk {
    /// Host path of the disk image.
    pub path: String,
    /// Whether the disk is attached read-only.
    #[serde(default)]
    pub readonly: bool,
}

/// Virtual machine configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Human-readable VM name.
    pub name: String,
    /// Number of virtual CPUs.
    pub cpus: u32,
    /// Memory size in MiB.
    pub memory_mb: u64,
    /// Kernel image path.
    pub kernel: String,
    /// Initrd image path.
    pub initrd: String,
    /// Kernel command line.
    pub cmdline: String,
    /// Attached disks.
    pub disks: Vec<Disk>,
    /// Hypervisor backend.
    pub hypervisor: Hypervisor,
    /// Root disk size in MiB.
    pub root_disk_size_mb: u64,
}

/// Disk usage summary for a virtual machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiskUsage {
    /// Used bytes.
    pub used_bytes: u64,
    /// Quota bytes.
    pub quota_bytes: u64,
    /// Usage percentage.
    pub usage_percent: f32,
}

/// Full virtual machine information.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Info {
    /// Unique VM identifier.
    pub vm_id: String,
    /// Human-readable VM name.
    pub name: String,
    /// Current lifecycle state.
    pub state: State,
    /// VM configuration.
    pub config: Config,
    /// Process identifier while running.
    pub pid: i32,
    /// Unix timestamp when the VM was created.
    pub created_at: i64,
    /// Unix timestamp when the VM last started.
    pub started_at: i64,
    /// Tap network device name.
    pub tap_device: String,
    /// MAC address assigned to the VM.
    pub mac_address: String,
    /// Optional disk usage summary.
    pub disk_usage: Option<DiskUsage>,
}

/// Request to create a virtual machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRequest {
    /// VM configuration.
    pub config: Config,
}

/// Response carrying the created VM identifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateResponse {
    /// Unique VM identifier.
    pub vm_id: String,
}

/// Marker request for starting a VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartRequest;

/// Request to stop a virtual machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StopRequest {
    /// Whether to force stop the VM.
    #[serde(default)]
    pub force: bool,
}

/// Marker request for deleting a VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteRequest;

/// Marker request for fetching a VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetRequest;

/// List of virtual machines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct List {
    /// Virtual machine entries.
    pub vms: Vec<Info>,
}

/// Response carrying the uploaded file path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadResponse {
    /// Destination path of the uploaded file.
    pub path: String,
}

/// Serial log output for a virtual machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerialLog {
    /// Serial console output text.
    pub output: String,
}
