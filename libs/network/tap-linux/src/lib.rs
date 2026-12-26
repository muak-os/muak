//! TUN/TAP device adapter that owns the queue descriptor and leaves bridge policy to the caller.

#![warn(missing_docs)]

pub mod error;

use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};

use rustix::fs::{Mode, OFlags};
use rustix::ioctl::{Opcode, Setter, opcode};

use crate::error::Result;

const TUN_DEVICE: &str = "/dev/net/tun";

const IFF_TAP: core::ffi::c_short = 0x0002;
const IFF_NO_PI: core::ffi::c_short = 0x1000;
const IFF_VNET_HDR: core::ffi::c_short = 0x4000;

const TUNSETIFF: Opcode = opcode::write::<core::ffi::c_int>(b'T', 202);
const TUNSETPERSIST: Opcode = opcode::write::<core::ffi::c_int>(b'T', 203);

const PERSIST: core::ffi::c_int = 1;
const NON_PERSIST: core::ffi::c_int = 0;

#[repr(C)]
struct IfReq {
    ifr_name: [u8; net_sys_linux::device::IF_NAME_MAX],
    ifr_flags: core::ffi::c_short,
    _padding: [u8; 22],
}

/// Creates a persistent TAP device named `name` with virtio headers enabled.
///
/// # Errors
///
/// Returns [`crate::error::TapError`] with the `InvalidName` variant when the name is empty or does not fit the
/// interface name buffer, and with the `Io` variant when the tun device cannot be opened or the `TUNSETIFF` or
/// `TUNSETPERSIST` ioctls fail.
pub fn create(name: &str) -> Result<OwnedFd> {
    let fd = attach(name)?;
    set_persist(fd.as_fd(), PERSIST)?;

    Ok(fd)
}

/// Deletes the persistent TAP device named `name`.
///
/// # Errors
///
/// Returns [`crate::error::TapError`] with the `InvalidName` variant when the name is empty or does not fit the
/// interface name buffer, and with the `Io` variant when the tun device cannot be opened or an ioctl fails. Both ioctls
/// also fail when the device cannot be changed: `TUNSETIFF` returns `EBUSY` while another queue holder keeps the device
/// attached, `EPERM` without `CAP_NET_ADMIN`, and `EINVAL` when the name exists but is not a TAP device or was created
/// with different queue flags. The kernel [`std::io::Error`] is kept as the source of the `Io` variant.
pub fn delete(name: &str) -> Result<()> {
    let fd = attach(name)?;

    set_persist(fd.as_fd(), NON_PERSIST)
}

fn attach(name: &str) -> Result<OwnedFd> {
    let mut ifr_name = [0_u8; net_sys_linux::device::IF_NAME_MAX];
    net_sys_linux::device::copy(name, &mut ifr_name)?;

    let ifr = IfReq {
        ifr_name,
        ifr_flags: IFF_TAP | IFF_NO_PI | IFF_VNET_HDR,
        _padding: [0_u8; 22],
    };

    let fd = rustix::fs::open(TUN_DEVICE, OFlags::RDWR | OFlags::CLOEXEC, Mode::empty())
        .map_err(std::io::Error::from)?;

    let set_iff = unsafe {
        // SAFETY: `Setter::new` packages a plain old data `ifreq` for `TUNSETIFF`.
        Setter::<TUNSETIFF, IfReq>::new(ifr)
    };
    unsafe {
        // SAFETY: The opcode and argument layout match the `TUNSETIFF` ioctl contract.
        rustix::ioctl::ioctl(&fd, set_iff)
    }
    .map_err(std::io::Error::from)?;

    Ok(fd)
}

fn set_persist(fd: BorrowedFd<'_>, persist: core::ffi::c_int) -> Result<()> {
    let set_persist = unsafe {
        // SAFETY: `Setter::new` packages the persistence flag for `TUNSETPERSIST`.
        Setter::<TUNSETPERSIST, core::ffi::c_int>::new(persist)
    };

    unsafe {
        // SAFETY: The opcode and argument layout match the `TUNSETPERSIST` ioctl contract.
        rustix::ioctl::ioctl(fd, set_persist)
    }
    .map_err(std::io::Error::from)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TapError;

    #[test]
    fn ifreq_matches_kernel_layout() {
        // ARRANGE
        let expected = 40;

        // ACT
        let length = size_of::<IfReq>();

        // ASSERT
        assert_eq!(length, expected);
    }

    #[test]
    fn create_rejects_invalid_name_before_touching_the_tun_device() {
        // ARRANGE
        let name = "tap-name-that-is-too-long";

        // ACT
        let result = create(name);

        // ASSERT
        assert!(matches!(result, Err(TapError::InvalidName)));
    }

    #[test]
    fn delete_rejects_invalid_name_before_touching_the_tun_device() {
        // ARRANGE
        let name = "";

        // ACT
        let result = delete(name);

        // ASSERT
        assert!(matches!(result, Err(TapError::InvalidName)));
    }
}
