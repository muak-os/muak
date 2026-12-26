//! Interface name to kernel index resolution.

use rustix::io::Errno;
use rustix::net::{AddressFamily, SocketFlags, SocketType, netdevice};

use crate::device;
use crate::error::{NetSysError, Result};

/// Resolves an interface name to its kernel index.
///
/// # Errors
///
/// Returns [`NetSysError::InvalidName`] when the name does not fit the interface name buffer, [`NetSysError::NotFound`]
/// when the link does not exist and [`NetSysError::Io`] for any other operating system error.
pub fn resolve(name: &netmodel::Name) -> Result<u32> {
    let mut buffer = [0_u8; device::IF_NAME_MAX];
    device::copy(name.as_str(), &mut buffer)?;

    let socket = rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::DGRAM,
        SocketFlags::CLOEXEC,
        None,
    )
    .map_err(|error| NetSysError::Io(std::io::Error::from(error)))?;

    netdevice::name_to_index(&socket, name.as_str()).map_err(|error| missing(name, error))
}

fn missing(name: &netmodel::Name, error: Errno) -> NetSysError {
    match error {
        Errno::NODEV | Errno::NXIO => NetSysError::NotFound(*name),
        error => NetSysError::Io(std::io::Error::from(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_finds_loopback() {
        // ARRANGE
        let name = netmodel::Name::new("lo").expect("loopback name");

        // ACT
        let result = resolve(&name);

        // ASSERT
        assert!(result.expect("loopback resolves") > 0);
    }

    #[test]
    fn resolve_rejects_missing_link() {
        // ARRANGE
        let name = netmodel::Name::new("nomissing0").expect("valid name");

        // ACT
        let result = resolve(&name);

        // ASSERT
        assert!(matches!(result, Err(NetSysError::NotFound(_))));
    }
}
