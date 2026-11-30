//! Filesystem primitives: temp files, modes, renames and directory sync.

use core::sync::atomic::{AtomicU64, Ordering};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use rustix::{fs as rfs, io as rio};

use crate::AtomicError;

static COUNTER: AtomicU64 = AtomicU64::new(0);

const TEMP_ATTEMPTS: u32 = 1024;
const DEFAULT_MODE: u32 = 0o666;

pub(crate) struct TempFile {
    path: PathBuf,
    armed: bool,
}

impl TempFile {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) const fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if self.armed {
            drop(fs::remove_file(&self.path));
        }
    }
}

pub(crate) fn io_error<E>(path: &Path, source: io::Error) -> AtomicError<E> {
    AtomicError::Io {
        path: path.to_path_buf(),
        source,
    }
}

pub(crate) fn create_unique(dest: &Path, mode: Option<u32>) -> io::Result<(TempFile, File)> {
    let mode = resolve_mode(dest, mode)?;
    for _ in 0..TEMP_ATTEMPTS {
        let path = unique_path(dest);
        match create_new(&path, mode) {
            Ok(file) => {
                let guard = TempFile { path, armed: true };
                apply_mode(&file, mode)?;
                return Ok((guard, file));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

pub(crate) fn create_fixed(
    dest: &Path,
    suffix: &str,
    mode: Option<u32>,
) -> io::Result<(TempFile, File)> {
    let mode = resolve_mode(dest, mode)?;
    let path = sibling(dest, suffix);
    let file = create_new(&path, mode)?;
    let guard = TempFile { path, armed: true };
    apply_mode(&file, mode)?;
    Ok((guard, file))
}

pub(crate) fn finish<E>(file: &mut File, guard: &TempFile) -> Result<(), AtomicError<E>> {
    file.flush()
        .map_err(|source| io_error(guard.path(), source))?;
    file.sync_all()
        .map_err(|source| io_error(guard.path(), source))
}

pub(crate) fn sibling(dest: &Path, suffix: &str) -> PathBuf {
    let mut name = dest.file_name().map_or_else(OsString::new, OsString::from);
    name.push(suffix);
    dest.with_file_name(name)
}

pub(crate) fn exists<E>(path: &Path) -> Result<bool, AtomicError<E>> {
    match fs::metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(io_error(path, source)),
    }
}

pub(crate) fn remove<E>(path: &Path) -> Result<bool, AtomicError<E>> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(io_error(path, source)),
    }
}

pub(crate) fn rename<E>(source: &Path, dest: &Path) -> Result<(), AtomicError<E>> {
    rfs::renameat(rfs::CWD, source, rfs::CWD, dest).map_err(|errno| io_error(source, errno.into()))
}

pub(crate) fn rename_noreplace<E>(source: &Path, dest: &Path) -> Result<(), AtomicError<E>> {
    rfs::renameat_with(
        rfs::CWD,
        source,
        rfs::CWD,
        dest,
        rfs::RenameFlags::NOREPLACE,
    )
    .map_err(|errno| map_rename(dest, errno))
}

pub(crate) fn exchange<E>(source: &Path, dest: &Path) -> Result<(), AtomicError<E>> {
    rfs::renameat_with(rfs::CWD, source, rfs::CWD, dest, rfs::RenameFlags::EXCHANGE)
        .map_err(|errno| map_rename(dest, errno))
}

pub(crate) fn sync_parent<E>(path: &Path) -> Result<(), AtomicError<E>> {
    let dir = parent(path);
    let file = File::open(dir).map_err(|source| io_error(dir, source))?;
    file.sync_all().map_err(|source| io_error(dir, source))
}

fn map_rename<E>(path: &Path, errno: rio::Errno) -> AtomicError<E> {
    if errno == rio::Errno::INVAL || errno == rio::Errno::NOSYS || errno == rio::Errno::OPNOTSUPP {
        AtomicError::Unsupported {
            path: path.to_path_buf(),
            feature: "renameat2",
        }
    } else {
        io_error(path, errno.into())
    }
}

fn resolve_mode(dest: &Path, mode: Option<u32>) -> io::Result<Option<u32>> {
    let existing = existing_mode(dest)?;
    Ok(mode.or(existing))
}

fn existing_mode(dest: &Path) -> io::Result<Option<u32>> {
    match fs::metadata(dest) {
        Ok(meta) if meta.is_dir() => Err(io::Error::from(io::ErrorKind::IsADirectory)),
        Ok(meta) => Ok(Some(meta.permissions().mode() & 0o777)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn create_new(path: &Path, mode: Option<u32>) -> io::Result<File> {
    OpenOptions::new()
        .mode(mode.unwrap_or(DEFAULT_MODE))
        .write(true)
        .create_new(true)
        .open(path)
}

fn apply_mode(file: &File, mode: Option<u32>) -> io::Result<()> {
    match mode {
        Some(mode) => file.set_permissions(fs::Permissions::from_mode(mode)),
        None => Ok(()),
    }
}

fn unique_path(dest: &Path) -> PathBuf {
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let mut name = dest.file_name().map_or_else(OsString::new, OsString::from);
    name.push(format!(".tmp.{pid}.{sequence}"));
    dest.with_file_name(name)
}

fn parent(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}
