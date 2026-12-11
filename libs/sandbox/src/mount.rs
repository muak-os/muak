//! Mounts a child performs before exec.

use core::ffi::CStr;
use std::path::Path;

#[cfg(all(feature = "mounts", feature = "spawn"))]
use rustix::fs::{self, FileType};

#[cfg(all(feature = "mounts", feature = "spawn"))]
use crate::error::Errno;
#[cfg(all(feature = "mounts", feature = "spawn"))]
use crate::sys::linux;

/// Device nodes from the host a container needs.
///
/// A pty needs a devpts mount and a `ptmx` taken from that instance, so a host bind of `/dev/ptmx` is not listed here: it cannot open the container's own terminal set.
pub const DEVICES: [&str; 6] = [
    "/dev/null",
    "/dev/zero",
    "/dev/full",
    "/dev/random",
    "/dev/urandom",
    "/dev/tty",
];

/// Filesystem a mount entry brings into the child.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source<'a> {
    /// Bind mount of an existing path.
    Bind(&'a Path),
    /// Bind mount of an existing path, read only whatever the source allows.
    BindReadOnly(&'a Path),
    /// Empty in memory filesystem, the usual sandbox root.
    Tmpfs,
    /// Kernel process table.
    Proc,
    /// Kernel device and bus tree.
    Sysfs,
    /// Pseudo terminal multiplexer.
    Devpts,
}

/// One mount the child performs before exec.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    /// What is mounted.
    pub source: Source<'a>,
    /// Where it is mounted, resolved in the child after the namespaces exist.
    pub target: &'a Path,
    /// Option string the filesystem understands, ignored by bind mounts.
    pub data: Option<&'a CStr>,
    /// Flags the new mount carries.
    pub flags: Flags,
}

/// Flags a mount carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flags {
    /// Mount read only.
    pub read_only: bool,
    /// Ignore set-user-ID and set-group-ID bits.
    pub no_suid: bool,
    /// Refuse device nodes.
    ///
    /// Binding a device node needs this cleared, or the bound node is unusable and opening it fails with `EACCES`.
    pub no_dev: bool,
    /// Refuse execution.
    pub no_exec: bool,
    /// Apply the mount to every submount of the source or target.
    pub recursive: bool,
}

impl Flags {
    /// Returns the secure default flags.
    #[must_use = "the flags are the value the caller asked for"]
    pub const fn new() -> Self {
        Self {
            read_only: false,
            no_suid: true,
            no_dev: true,
            no_exec: true,
            recursive: true,
        }
    }
}

impl Default for Flags {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> Entry<'a> {
    /// Returns a bind mount of the device node `source` that keeps the node usable.
    ///
    /// [`Flags::new`] refuses device nodes, which is right for a filesystem but makes a bound node unusable, so the entry clears [`Flags::no_dev`].
    #[must_use = "the entry is the value the caller asked for"]
    pub const fn device(source: &'a Path, target: &'a Path) -> Self {
        Self {
            source: Source::Bind(source),
            target,
            data: None,
            flags: Flags {
                no_dev: false,
                ..Flags::new()
            },
        }
    }
}

/// Makes the mount namespace private, then mounts every entry in order.
#[cfg(all(feature = "mounts", feature = "spawn"))]
pub(crate) fn apply(entries: &[Entry<'_>]) -> Result<(), Errno> {
    linux::mount::private_root()?;

    entries.iter().try_for_each(entry)
}

#[cfg(all(feature = "mounts", feature = "spawn"))]
fn entry(entry: &Entry<'_>) -> Result<(), Errno> {
    prepare(entry)?;

    match entry.source {
        Source::Bind(source) => linux::mount::bind(source, entry.target, entry.flags),
        Source::BindReadOnly(source) => {
            let flags = Flags {
                read_only: true,
                ..entry.flags
            };

            linux::mount::bind(source, entry.target, flags)
        }
        Source::Tmpfs => linux::mount::filesystem(c"tmpfs", entry.target, entry.data, entry.flags),
        Source::Proc => linux::mount::filesystem(c"proc", entry.target, entry.data, entry.flags),
        Source::Sysfs => linux::mount::filesystem(c"sysfs", entry.target, entry.data, entry.flags),
        Source::Devpts => {
            linux::mount::filesystem(c"devpts", entry.target, entry.data, entry.flags)
        }
    }
}

// Makes the target exist before the mount reaches it, so the caller does not have to pre-create every directory and placeholder.
#[cfg(all(feature = "mounts", feature = "spawn"))]
fn prepare(entry: &Entry<'_>) -> Result<(), Errno> {
    match entry.source {
        Source::Bind(source) | Source::BindReadOnly(source) => {
            let stat = fs::stat(source).map_err(Errno::from)?;
            let kind = if FileType::from_raw_mode(stat.st_mode) == FileType::Directory {
                linux::target::Kind::Dir
            } else {
                linux::target::Kind::File
            };

            linux::target::prepare(entry.target, kind)
        }
        Source::Tmpfs | Source::Proc | Source::Sysfs | Source::Devpts => {
            linux::target::prepare(entry.target, linux::target::Kind::Dir)
        }
    }
}
