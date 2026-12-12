//! Mount targets the child creates before mounting.

use core::ffi::CStr;
use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Component, Path};

use rustix::fs::{self, AtFlags, FileType, Mode, OFlags};
use rustix::io;

use crate::error::Errno;

const COMPONENT_LIMIT: usize = 256;

/// Kind of node a mount target has to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Directory a filesystem or a directory bind mounts on.
    Dir,
    /// File a single file bind mounts on.
    File,
}

/// Creates whatever part of `target` is missing so it can be mounted on, never following a link.
///
/// # Errors
///
/// Returns `EINVAL`, `ENAMETOOLONG`, `ELOOP`, `ENOTDIR`, `EISDIR` or the failed call's errno.
pub(crate) fn prepare(target: &Path, kind: Kind) -> Result<(), Errno> {
    if !target.is_absolute() {
        return Err(Errno::new(libc::EINVAL));
    }
    let mut current = fs::open(
        "/",
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(Errno::from)?;
    let mut buffer = [0_u8; COMPONENT_LIMIT];
    let mut components = target.components().peekable();
    loop {
        let Some(component) = components.next() else {
            return Ok(());
        };
        let name = match component {
            Component::RootDir | Component::CurDir => continue,
            Component::ParentDir | Component::Prefix(_) => return Err(Errno::new(libc::EINVAL)),
            Component::Normal(component) => name(component, &mut buffer)?,
        };
        if components.peek().is_none() {
            return leaf(&current, name, kind);
        }
        current = directory(&current, name)?;
    }
}

fn leaf(dir: &OwnedFd, name: &CStr, kind: Kind) -> Result<(), Errno> {
    match kind {
        Kind::Dir => directory(dir, name).map(|_opened| ()),
        Kind::File => file(dir, name),
    }
}

fn directory(dir: &OwnedFd, name: &CStr) -> Result<OwnedFd, Errno> {
    match open_directory(dir, name) {
        Ok(opened) => Ok(opened),
        Err(error) if error == io::Errno::NOENT => {
            match fs::mkdirat(dir, name, Mode::from_bits_truncate(0o755)) {
                Ok(()) => {}
                Err(error) if error == io::Errno::EXIST => {}
                Err(error) => return Err(Errno::from(error)),
            }
            open_directory(dir, name).map_err(|error| refusal(dir, name, error))
        }
        Err(error) => Err(refusal(dir, name, error)),
    }
}

fn file(dir: &OwnedFd, name: &CStr) -> Result<(), Errno> {
    let flags = OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::WRONLY | OFlags::CLOEXEC;
    match fs::openat(dir, name, flags, Mode::from_bits_truncate(0o644)) {
        Ok(_created) => Ok(()),
        Err(error) if error == io::Errno::EXIST => existing(dir, name),
        Err(error) => Err(Errno::from(error)),
    }
}

fn existing(dir: &OwnedFd, name: &CStr) -> Result<(), Errno> {
    let stat = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(Errno::from)?;
    match FileType::from_raw_mode(stat.st_mode) {
        FileType::RegularFile
        | FileType::CharacterDevice
        | FileType::BlockDevice
        | FileType::Fifo
        | FileType::Socket => Ok(()),
        FileType::Directory => Err(Errno::new(libc::EISDIR)),
        FileType::Symlink | FileType::Unknown => Err(Errno::new(libc::ELOOP)),
    }
}

fn open_directory(dir: &OwnedFd, name: &CStr) -> Result<OwnedFd, io::Errno> {
    fs::openat(
        dir,
        name,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
}

fn refusal(dir: &OwnedFd, name: &CStr, error: io::Errno) -> Errno {
    let symlink = error == io::Errno::NOTDIR
        && fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::Symlink);
    if symlink {
        Errno::new(libc::ELOOP)
    } else {
        Errno::from(error)
    }
}

fn name<'a>(component: &OsStr, buffer: &'a mut [u8; COMPONENT_LIMIT]) -> Result<&'a CStr, Errno> {
    let bytes = component.as_bytes();
    let room = buffer
        .get_mut(..=bytes.len())
        .ok_or_else(|| Errno::new(libc::ENAMETOOLONG))?;
    let (text, nul) = room.split_at_mut(bytes.len());
    text.copy_from_slice(bytes);
    nul.fill(0);

    CStr::from_bytes_with_nul(room).map_err(|_invalid| Errno::new(libc::EINVAL))
}
