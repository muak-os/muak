//! Pre-bound UNIX sockets for supervised services.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketFlags, SocketType};

/// Returns the canonical socket path for a named service within a services directory.
pub(crate) fn path(services_dir: &Path, name: &str) -> PathBuf {
    services_dir.join(format!("{name}.sock"))
}

/// Pre-binds and listens on a UNIX stream socket.
pub(crate) fn pre_bind(path: &Path) -> Result<OwnedFd> {
    drop(std::fs::remove_file(path));

    let fd = net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )
    .context("Failed to create socket")?;

    let addr = SocketAddrUnix::new(path).context("Failed to build socket address")?;
    net::bind(&fd, &addr).context("Failed to bind socket")?;
    net::listen(&fd, 128).context("Failed to listen on socket")?;

    Ok(fd)
}

/// Pre-binds sockets for every named service and returns the successful descriptors.
pub(crate) fn pre_bind_all<'a>(
    services_dir: &Path,
    names: impl IntoIterator<Item = &'a str>,
) -> HashMap<String, OwnedFd> {
    let mut fds = HashMap::new();
    for name in names {
        match pre_bind(&path(services_dir, name)) {
            Ok(fd) => {
                fds.insert(name.to_owned(), fd);
            }
            Err(error) => kmsg::warn!("Failed to pre-bind socket for {name}: {error}"),
        }
    }

    fds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_places_the_socket_in_the_services_directory() {
        // ARRANGE
        let dir = Path::new("/run/services");

        // ACT
        let socket_path = path(dir, "apid");

        // ASSERT
        assert_eq!(socket_path, dir.join("apid.sock"));
    }

    #[test]
    fn pre_bind_creates_a_listening_socket() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let socket_path = path(dir.path(), "svc");

        // ACT
        let fd = pre_bind(&socket_path).expect("pre-bind succeeds");

        // ASSERT
        assert!(socket_path.exists(), "socket file should exist");
        drop(fd);
    }

    #[test]
    fn pre_bind_all_returns_successful_sockets_only() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let names = ["good", "bad/name"];

        // ACT
        let fds = pre_bind_all(dir.path(), names);

        // ASSERT
        assert!(fds.contains_key("good"));
        assert!(!fds.contains_key("bad/name"));
    }
}
