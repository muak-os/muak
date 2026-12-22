//! Interface name to kernel index resolution.

use std::io;

use crate::device::{self, IF_NAME_MAX};
use crate::error::{NetSysError, Result};

/// Resolves an interface name to its kernel index.
///
/// # Errors
///
/// Returns [`NetSysError::InvalidName`] when the name does not fit the interface name buffer, [`NetSysError::NotFound`]
/// when the link does not exist and [`NetSysError::Io`] for any other operating system error.
pub fn resolve(name: &netmodel::Name) -> Result<u32> {
    let mut buffer = [0_u8; IF_NAME_MAX];
    device::copy(name.as_str(), &mut buffer)?;

    // SAFETY: `buffer` holds a NUL terminated interface name and the pointer is valid for the call.
    let index = unsafe { libc::if_nametoindex(buffer.as_ptr().cast()) };
    if index == 0 {
        return Err(missing(name, io::Error::last_os_error()));
    }

    Ok(index)
}

fn missing(name: &netmodel::Name, error: io::Error) -> NetSysError {
    match error.raw_os_error() {
        Some(libc::ENODEV | libc::ENXIO) => NetSysError::NotFound(*name),
        _ => NetSysError::Io(error),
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
