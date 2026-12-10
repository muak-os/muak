//! Identity map of an unprivileged user namespace.

#[cfg(all(feature = "namespaces", feature = "spawn"))]
use core::ffi::CStr;
#[cfg(all(feature = "namespaces", feature = "spawn"))]
use std::os::fd::OwnedFd;

#[cfg(all(feature = "namespaces", feature = "spawn"))]
use rustix::fs::{Mode, OFlags};

#[cfg(all(feature = "namespaces", feature = "spawn"))]
use crate::error::Errno;

// Room for the longest line written here, which is "0 4294967295 1" with its newline.
#[cfg(all(feature = "namespaces", feature = "spawn"))]
const LINE_LIMIT: usize = 32;

/// Host identity a container root maps onto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Map {
    host_uid: u32,
    host_gid: u32,
}

// Formats one whole line before the write, because a pseudo file that parses a map rejects the second write of a line at any offset.
#[cfg(all(feature = "namespaces", feature = "spawn"))]
struct Line {
    bytes: [u8; LINE_LIMIT],
    filled: usize,
}

impl Map {
    /// Returns a map whose container root is `uid` and `gid` on the host.
    ///
    /// An unprivileged caller has to pass its own effective identifiers here: the kernel takes a single line map only when it names the identity of the process writing it, and refuses any other pair with `EPERM`.
    #[must_use = "the map is the value the caller asked for"]
    pub const fn root_to(uid: u32, gid: u32) -> Self {
        Self {
            host_uid: uid,
            host_gid: gid,
        }
    }
}

#[cfg(all(feature = "namespaces", feature = "spawn"))]
impl Line {
    const fn new() -> Self {
        Self {
            bytes: [0_u8; LINE_LIMIT],
            filled: 0,
        }
    }

    fn text(&self) -> &[u8] {
        self.bytes.get(..self.filled).unwrap_or_default()
    }
}

#[cfg(all(feature = "namespaces", feature = "spawn"))]
impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.filled.saturating_add(s.len());
        let room = self
            .bytes
            .get_mut(self.filled..end)
            .ok_or(core::fmt::Error)?;
        room.copy_from_slice(s.as_bytes());
        self.filled = end;

        Ok(())
    }
}

/// Writes the single line identity map `map` asks for in the current user namespace.
///
/// Writes `/proc/self/setgroups` first, then `/proc/self/uid_map`, then `/proc/self/gid_map`, so an error can be traced back to the file the kernel refused.
/// Must run in the child that owns the new user namespace, before it assumes any identity.
#[cfg(all(feature = "namespaces", feature = "spawn"))]
pub(crate) fn apply(map: Map) -> Result<(), Errno> {
    // The group denial has to come first: with it in place an unprivileged writer is allowed to write the gid map, without it the kernel refuses.
    write(c"/proc/self/setgroups", format_args!("deny"))?;
    write(
        c"/proc/self/uid_map",
        format_args!("0 {} 1\n", map.host_uid),
    )?;
    write(
        c"/proc/self/gid_map",
        format_args!("0 {} 1\n", map.host_gid),
    )
}

#[cfg(all(feature = "namespaces", feature = "spawn"))]
fn write(path: &CStr, value: core::fmt::Arguments<'_>) -> Result<(), Errno> {
    let mut line = Line::new();
    core::fmt::write(&mut line, value).map_err(|_formatted| Errno::new(libc::EINVAL))?;
    let descriptor = rustix::fs::open(path, OFlags::WRONLY | OFlags::CLOEXEC, Mode::empty())
        .map_err(Errno::from)?;
    commit(&descriptor, line.text())
}

#[cfg(all(feature = "namespaces", feature = "spawn"))]
fn commit(descriptor: &OwnedFd, text: &[u8]) -> Result<(), Errno> {
    let written = loop {
        match rustix::io::write(descriptor, text) {
            Err(error) if error == rustix::io::Errno::INTR => {}
            result => break result.map_err(Errno::from)?,
        }
    };
    // A short line is still a failure: the kernel either took the whole line or refused it, and the child reports the error either way.
    if written != text.len() {
        return Err(Errno::new(libc::EIO));
    }

    Ok(())
}
