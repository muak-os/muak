//! Accessors and builders for a partition.

use std::path::{Path, PathBuf};

use super::Partition;

impl Partition {
    /// Creates a partition with the attributes the kernel always reports.
    #[must_use = "dropping the partition discards the kernel record"]
    pub const fn new(
        number: u32,
        start_sector: u64,
        size_bytes: u64,
        name: String,
        path: PathBuf,
    ) -> Self {
        Self {
            number,
            start_sector,
            size_bytes,
            name,
            path,
            fstype: None,
            gpt_name: None,
            mount_point: None,
        }
    }

    /// Returns the partition number in the partition table.
    #[must_use = "callers need the number to identify the partition"]
    pub const fn number(&self) -> u32 {
        self.number
    }

    /// Returns the first sector of the partition.
    #[must_use = "callers need the start sector to inspect the layout"]
    pub const fn start_sector(&self) -> u64 {
        self.start_sector
    }

    /// Returns the capacity in bytes.
    #[must_use = "callers need the size to display the partition"]
    pub const fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    /// Returns the kernel device name, for example `sda1`.
    #[must_use = "callers need the name to identify the partition"]
    pub const fn name(&self) -> &str {
        self.name.as_str()
    }

    /// Returns the kernel device path, for example `/dev/sda1`.
    #[must_use = "callers need the path to address the device"]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the filesystem detected on the partition or, for an encrypted
    /// container, its contents.
    #[must_use = "callers need the filesystem to describe the partition"]
    pub fn fstype(&self) -> Option<&str> {
        self.fstype.as_deref()
    }

    /// Returns the GPT partition name, when the table carries one.
    #[must_use = "callers need the name to detect Muak roles"]
    pub fn gpt_name(&self) -> Option<&str> {
        self.gpt_name.as_deref()
    }

    /// Returns the mount point the partition is mounted on, when mounted.
    #[must_use = "callers need the mount point to guard mounted partitions"]
    pub fn mount_point(&self) -> Option<&str> {
        self.mount_point.as_deref()
    }

    /// Sets the filesystem detected on the partition.
    #[must_use = "builders do nothing unless chained"]
    pub fn with_fstype(mut self, fstype: Option<String>) -> Self {
        self.fstype = fstype;
        self
    }

    /// Sets the GPT partition name.
    #[must_use = "builders do nothing unless chained"]
    pub fn with_gpt_name(mut self, gpt_name: Option<String>) -> Self {
        self.gpt_name = gpt_name;
        self
    }

    /// Sets the mount point the partition is mounted on.
    #[must_use = "builders do nothing unless chained"]
    pub fn with_mount_point(mut self, mount_point: Option<String>) -> Self {
        self.mount_point = mount_point;
        self
    }
}
