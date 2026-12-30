//! Binding of declared socket paths before service startup.

use std::fs::Permissions;
use std::os::fd::OwnedFd;
use std::os::unix::fs::{FileTypeExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketFlags, SocketType};

use super::parse::{DEFAULT_DIRECTORY_MODE, Declaration};

const LISTEN_BACKLOG: i32 = 128;
const MANAGER_SOCKET_MODE: u32 = 0o600;

/// A service socket bound before the supervisor starts.
#[derive(Debug)]
pub(crate) struct Bound {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) fd: OwnedFd,
}

/// Binds and listens on the socket described by `declaration`.
pub(crate) fn bind(declaration: Declaration) -> Result<Bound> {
    let (mode, directory_mode) = declaration
        .modes()
        .with_context(|| format!("socket path {}", declaration.path.display()))?;
    let Declaration { name, path, .. } = declaration;
    let fd = bind_path(&path, mode, directory_mode)?;

    Ok(Bound { name, path, fd })
}

/// Binds and listens on the manager socket using owner-only permissions.
pub(crate) fn manager_listener(path: &Path) -> Result<tokio::net::UnixListener> {
    let fd = bind_path(path, MANAGER_SOCKET_MODE, DEFAULT_DIRECTORY_MODE)?;
    let listener = std::os::unix::net::UnixListener::from(fd);
    if let Err(error) = listener.set_nonblocking(true) {
        drop(listener);
        remove_created(path);
        return Err(error).context("Failed to set socket to non-blocking");
    }

    match tokio::net::UnixListener::from_std(listener) {
        Ok(listener) => Ok(listener),
        Err(error) => {
            remove_created(path);
            Err(error).context("Failed to register socket with tokio")
        }
    }
}

pub(crate) fn remove_stale(path: &Path) -> Result<()> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("Failed to inspect socket path {}", path.display()));
        }
    };
    if !metadata.file_type().is_socket() {
        bail!(
            "Refusing to remove {}: existing path is not a UNIX socket",
            path.display()
        );
    }
    std::fs::remove_file(path)
        .with_context(|| format!("Failed to remove stale socket {}", path.display()))?;

    Ok(())
}

pub(crate) fn remove_created(path: &Path) {
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        kmsg::warn!("Failed to remove socket {}: {error}", path.display());
    }
}

fn bind_path(path: &Path, socket_mode: u32, directory_mode: u32) -> Result<OwnedFd> {
    create_parent(path, directory_mode)?;
    remove_stale(path)?;
    let fd = listen(path)?;
    if let Err(error) = set_mode(path, socket_mode) {
        drop(fd);
        remove_created(path);
        return Err(error);
    }

    Ok(fd)
}

fn create_parent(path: &Path, mode: u32) -> Result<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    for directory in missing_directories(parent)?.into_iter().rev() {
        create_directory(&directory, mode)?;
    }

    Ok(())
}

fn missing_directories(parent: &Path) -> Result<Vec<PathBuf>> {
    let mut missing = Vec::new();
    let mut current = parent;
    loop {
        match std::fs::symlink_metadata(current) {
            Ok(_) => return Ok(missing),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing.push(current.to_path_buf());
            }
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("Failed to inspect directory {}", current.display()));
            }
        }
        let Some(ancestor) = current.parent() else {
            return Ok(missing);
        };
        if ancestor == current {
            return Ok(missing);
        }
        current = ancestor;
    }
}

fn create_directory(directory: &Path, mode: u32) -> Result<()> {
    std::fs::create_dir_all(directory)
        .with_context(|| format!("Failed to create directory {}", directory.display()))?;
    std::fs::set_permissions(directory, Permissions::from_mode(mode))
        .with_context(|| format!("Failed to set mode {mode:04o} on {}", directory.display()))?;

    Ok(())
}

fn listen(path: &Path) -> Result<OwnedFd> {
    let fd = net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )
    .context("Failed to create socket")?;
    let address = SocketAddrUnix::new(path).context("Failed to build socket address")?;
    net::bind(&fd, &address)
        .with_context(|| format!("Failed to bind socket {}", path.display()))?;
    if let Err(error) = net::listen(&fd, LISTEN_BACKLOG)
        .with_context(|| format!("Failed to listen on socket {}", path.display()))
    {
        drop(fd);
        remove_created(path);
        return Err(error);
    }

    Ok(fd)
}

fn set_mode(path: &Path, mode: u32) -> Result<()> {
    std::fs::set_permissions(path, Permissions::from_mode(mode))
        .with_context(|| format!("Failed to set mode {mode:04o} on socket {}", path.display()))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declaration(name: &str, path: &Path) -> Declaration {
        Declaration {
            name: name.to_owned(),
            path: path.to_path_buf(),
            mode: None,
            directory_mode: None,
        }
    }

    fn mode_of(path: &Path) -> u32 {
        std::fs::symlink_metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o7777
    }

    #[tokio::test]
    async fn manager_listener_creates_a_listening_socket_with_owner_only_mode() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested/granola.sock");

        // ACT
        let listener = manager_listener(&path).expect("listener");

        // ASSERT
        let _stream = tokio::net::UnixStream::connect(&path)
            .await
            .expect("connect to listening socket");
        assert_eq!(mode_of(&path), 0o600);
        assert_eq!(mode_of(path.parent().unwrap()), 0o755);
        drop(listener);
    }

    #[test]
    fn bind_creates_a_listening_socket_with_default_modes() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested/api.sock");

        // ACT
        let bound = bind(declaration("api", &path)).expect("bind succeeds");

        // ASSERT
        assert_eq!(bound.name, "api");
        assert_eq!(bound.path, path);
        assert_eq!(mode_of(&path), 0o666);
        assert_eq!(mode_of(path.parent().unwrap()), 0o755);
    }

    #[test]
    fn bind_applies_explicit_socket_and_directory_modes() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("private/api.sock");
        let mut declaration = declaration("api", &path);
        declaration.mode = Some("0600".to_owned());
        declaration.directory_mode = Some("0700".to_owned());

        // ACT
        let bound = bind(declaration).expect("bind succeeds");

        // ASSERT
        assert_eq!(mode_of(&path), 0o600);
        assert_eq!(mode_of(path.parent().unwrap()), 0o700);
        drop(bound);
    }

    #[test]
    fn bind_keeps_existing_directory_mode() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let parent = dir.path().join("existing");
        std::fs::create_dir_all(&parent).unwrap();
        std::fs::set_permissions(&parent, Permissions::from_mode(0o750)).unwrap();
        let path = parent.join("api.sock");
        let mut declaration = declaration("api", &path);
        declaration.directory_mode = Some("0700".to_owned());

        // ACT
        let bound = bind(declaration).expect("bind succeeds");

        // ASSERT
        assert_eq!(mode_of(&parent), 0o750);
        drop(bound);
    }

    #[test]
    fn bind_replaces_a_stale_socket() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("api.sock");
        let first = bind(declaration("api", &path)).expect("first bind");
        drop(first);

        // ACT
        let second = bind(declaration("api", &path)).expect("second bind succeeds");

        // ASSERT
        assert!(path.exists());
        drop(second);
    }

    #[test]
    fn bind_refuses_to_remove_a_regular_file() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("api.sock");
        std::fs::write(&path, b"keep").unwrap();

        // ACT
        let error = bind(declaration("api", &path)).expect_err("regular file must be refused");

        // ASSERT
        assert!(
            error.to_string().contains("not a UNIX socket"),
            "unexpected error: {error}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"keep");
    }

    #[test]
    fn bind_refuses_to_remove_a_symlink() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("target");
        std::fs::write(&target, b"keep").unwrap();
        let path = dir.path().join("api.sock");
        std::os::unix::fs::symlink(&target, &path).unwrap();

        // ACT
        let error = bind(declaration("api", &path)).expect_err("symlink must be refused");

        // ASSERT
        assert!(
            error.to_string().contains("not a UNIX socket"),
            "unexpected error: {error}"
        );
        assert!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
    }

    #[test]
    fn bind_refuses_to_remove_a_directory() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("api.sock");
        std::fs::create_dir_all(&path).unwrap();

        // ACT
        let error = bind(declaration("api", &path)).expect_err("directory must be refused");

        // ASSERT
        assert!(
            error.to_string().contains("not a UNIX socket"),
            "unexpected error: {error}"
        );
        assert!(path.is_dir());
    }

    #[test]
    fn bind_errors_when_parent_is_not_a_directory() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let parent = dir.path().join("file");
        std::fs::write(&parent, b"keep").unwrap();
        let path = parent.join("api.sock");

        // ACT
        let error = bind(declaration("api", &path)).expect_err("bind must fail");

        // ASSERT
        assert_ne!(error.to_string(), "");
        assert!(parent.is_file());
    }
}
