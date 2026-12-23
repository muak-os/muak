//! Neutral descriptions of a block device and its partitions.

mod partition;

use std::path::{Path, PathBuf};

/// A physical disk reported by the kernel.
#[derive(Debug, Clone)]
pub struct Disk {
    name: String,
    path: PathBuf,
    size_bytes: u64,
    model: String,
    serial: Option<String>,
    wwid: Option<String>,
    bus_path: Option<String>,
    subsystem: Option<String>,
    rotational: bool,
    removable: bool,
    read_only: bool,
    partitions: Vec<Partition>,
}

impl Disk {
    /// Creates a disk with the attributes the kernel always reports.
    #[must_use = "dropping the disk discards the kernel record"]
    pub const fn new(name: String, path: PathBuf, size_bytes: u64, model: String) -> Self {
        Self {
            name,
            path,
            size_bytes,
            model,
            serial: None,
            wwid: None,
            bus_path: None,
            subsystem: None,
            rotational: false,
            removable: false,
            read_only: false,
            partitions: Vec::new(),
        }
    }

    /// Returns the kernel device name, for example `sda`.
    #[must_use = "callers need the name to identify the disk"]
    pub const fn name(&self) -> &str {
        self.name.as_str()
    }

    /// Returns the kernel device path, for example `/dev/sda`.
    #[must_use = "callers need the path to address the device"]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the capacity in bytes.
    #[must_use = "callers need the size to validate and plan the disk"]
    pub const fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    /// Returns the model string, or the kernel device name when the Linux
    /// inventory reader found no model.
    #[must_use = "callers need the model to display or match the disk"]
    pub const fn model(&self) -> &str {
        self.model.as_str()
    }

    /// Returns the serial string reported by the device.
    #[must_use = "callers need the serial to identify the disk"]
    pub fn serial(&self) -> Option<&str> {
        self.serial.as_deref()
    }

    /// Returns the world wide identifier reported by the device.
    #[must_use = "callers need the wwid to identify the disk"]
    pub fn wwid(&self) -> Option<&str> {
        self.wwid.as_deref()
    }

    /// Returns the bus path of the device below `/sys/devices`.
    #[must_use = "callers need the bus path to display or match the disk"]
    pub fn bus_path(&self) -> Option<&str> {
        self.bus_path.as_deref()
    }

    /// Returns the subsystem the device is attached to, for example `scsi`.
    #[must_use = "callers need the subsystem to display or match the disk"]
    pub fn subsystem(&self) -> Option<&str> {
        self.subsystem.as_deref()
    }

    /// Returns whether the device reports rotational media.
    #[must_use = "callers need the flag to filter and display the disk"]
    pub const fn rotational(&self) -> bool {
        self.rotational
    }

    /// Returns whether the device is removable.
    #[must_use = "callers need the flag to display the disk"]
    pub const fn removable(&self) -> bool {
        self.removable
    }

    /// Returns whether the device is read-only.
    #[must_use = "callers need the flag to guard against writing"]
    pub const fn read_only(&self) -> bool {
        self.read_only
    }

    /// Returns the partitions the kernel reports, ordered by number.
    #[must_use = "callers need the partitions to inspect the disk layout"]
    pub fn partitions(&self) -> &[Partition] {
        &self.partitions
    }

    /// Sets the serial string reported by the device.
    #[must_use = "builders do nothing unless chained"]
    pub fn with_serial(mut self, serial: Option<String>) -> Self {
        self.serial = serial;
        self
    }

    /// Sets the world wide identifier reported by the device.
    #[must_use = "builders do nothing unless chained"]
    pub fn with_wwid(mut self, wwid: Option<String>) -> Self {
        self.wwid = wwid;
        self
    }

    /// Sets the bus path of the device below `/sys/devices`.
    #[must_use = "builders do nothing unless chained"]
    pub fn with_bus_path(mut self, bus_path: Option<String>) -> Self {
        self.bus_path = bus_path;
        self
    }

    /// Sets the subsystem the device is attached to.
    #[must_use = "builders do nothing unless chained"]
    pub fn with_subsystem(mut self, subsystem: Option<String>) -> Self {
        self.subsystem = subsystem;
        self
    }

    /// Sets whether the device reports rotational media.
    #[must_use = "builders do nothing unless chained"]
    pub const fn with_rotational(mut self, rotational: bool) -> Self {
        self.rotational = rotational;
        self
    }

    /// Sets whether the device is removable.
    #[must_use = "builders do nothing unless chained"]
    pub const fn with_removable(mut self, removable: bool) -> Self {
        self.removable = removable;
        self
    }

    /// Sets whether the device is read-only.
    #[must_use = "builders do nothing unless chained"]
    pub const fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// Sets the partitions the kernel reports on the disk.
    #[must_use = "builders do nothing unless chained"]
    pub fn with_partitions(mut self, partitions: Vec<Partition>) -> Self {
        self.partitions = partitions;
        self
    }
}

/// A partition of a physical disk.
#[derive(Debug, Clone)]
pub struct Partition {
    number: u32,
    start_sector: u64,
    size_bytes: u64,
    name: String,
    path: PathBuf,
    fstype: Option<String>,
    gpt_name: Option<String>,
    mount_point: Option<String>,
}
