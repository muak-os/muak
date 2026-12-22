//! Interface name buffers and `SO_BINDTODEVICE` binding.

use std::io;
use std::os::fd::{AsRawFd as _, BorrowedFd};

use crate::error::{NetSysError, Result};

/// Size of the kernel interface name buffer, including the NUL terminator.
pub const IF_NAME_MAX: usize = libc::IFNAMSIZ;

/// Copies `name` into `buffer` as a NUL terminated interface name.
///
/// # Errors
///
/// Returns [`NetSysError::InvalidName`] when `name` is empty or does not fit `buffer` together with the NUL terminator.
pub fn copy(name: &str, buffer: &mut [u8; IF_NAME_MAX]) -> Result<usize> {
    let bytes = name.as_bytes();
    let length = bytes.len().saturating_add(1);
    if bytes.is_empty() || length > IF_NAME_MAX {
        return Err(NetSysError::InvalidName);
    }

    buffer.fill(0);
    let (head, _terminator) = buffer.split_at_mut(bytes.len());
    head.copy_from_slice(bytes);

    Ok(length)
}

/// Binds `fd` to the interface named `device` through `SO_BINDTODEVICE`.
///
/// # Errors
///
/// Returns [`NetSysError::InvalidName`] when the name is empty or does not fit the interface name buffer,
/// [`NetSysError::InvalidNameLength`] when the name length does not fit `socklen_t`, and [`NetSysError::Io`] when the
/// socket option fails.
pub fn bind(fd: BorrowedFd<'_>, device: &str) -> Result<()> {
    let mut name = [0_u8; IF_NAME_MAX];
    let length = copy(device, &mut name)?;
    let length =
        libc::socklen_t::try_from(length).map_err(|_error| NetSysError::InvalidNameLength)?;

    // SAFETY: `name` holds a NUL terminated device name of `length` bytes and `fd` is an open socket.
    let result = unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_BINDTODEVICE,
            name.as_ptr().cast::<libc::c_void>(),
            length,
        )
    };

    if result == 0 {
        Ok(())
    } else {
        Err(NetSysError::Io(io::Error::last_os_error()))
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd as _;
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn copy_nul_terminates() {
        // ARRANGE
        let mut buffer = [0xff_u8; IF_NAME_MAX];

        // ACT
        let length = copy("eth0", &mut buffer).expect("valid device name");

        // ASSERT
        assert_eq!(length, 5);
        assert_eq!(buffer[..5], *b"eth0\0");
        assert_eq!(buffer[5], 0);
    }

    #[test]
    fn copy_zero_fills_the_unused_tail() {
        // ARRANGE
        let mut buffer = [0xff_u8; IF_NAME_MAX];

        // ACT
        copy("eth0", &mut buffer).expect("valid device name");

        // ASSERT
        assert!(buffer[5..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn copy_rejects_empty_names() {
        // ARRANGE
        let mut buffer = [0_u8; IF_NAME_MAX];

        // ACT
        let result = copy("", &mut buffer);

        // ASSERT
        assert!(matches!(result, Err(NetSysError::InvalidName)));
    }

    #[test]
    fn copy_rejects_names_that_do_not_fit() {
        // ARRANGE
        let mut buffer = [0_u8; IF_NAME_MAX];
        let too_long = "a".repeat(IF_NAME_MAX);

        // ACT
        let result = copy(&too_long, &mut buffer);

        // ASSERT
        assert!(matches!(result, Err(NetSysError::InvalidName)));
    }

    #[test]
    fn bind_rejects_invalid_names_before_the_socket_option() {
        // ARRANGE
        let (socket, _peer) = UnixStream::pair().expect("unix socket pair should open");

        // ACT
        let result = bind(socket.as_fd(), "");

        // ASSERT
        assert!(matches!(result, Err(NetSysError::InvalidName)));
    }
}
