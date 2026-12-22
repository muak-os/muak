//! `sockaddr_ll` layout, construction, and bound address recovery.

use std::io;
use std::os::fd::BorrowedFd;

use rustix::net;
use rustix::net::addr::{SocketAddrArg, SocketAddrLen, SocketAddrOpaque};

use crate::error::{AfpacketError, Result};

pub(crate) const ETH_ALEN: usize = 6;
const ETH_ALEN_U8: u8 = 6;
const ETH_PROTOCOL_IP: u16 = 0x0800_u16.to_be();
const SOCK_ADDR_LL_LEN: SocketAddrLen = 20;
const SOCK_ADDR_LL_INDEX_LEN: SocketAddrLen = 8;

#[repr(C)]
pub(crate) struct SockAddrLl {
    family: u16,
    protocol: u16,
    if_index: i32,
    hatype: u16,
    packet_type: u8,
    hardware_addr_len: u8,
    address: [u8; 8],
}

#[repr(C)]
struct SockAddrLlIndex {
    family: u16,
    protocol: u16,
    if_index: i32,
}

// SAFETY: `SockAddrLl` is `repr(C)` and matches the kernel ABI for `sockaddr_ll`, and
// `SOCK_ADDR_LL_LEN` is the exact length the kernel expects for `AF_PACKET` calls.
unsafe impl SocketAddrArg for SockAddrLl {
    unsafe fn with_sockaddr<R>(
        &self,
        f: impl FnOnce(*const SocketAddrOpaque, SocketAddrLen) -> R,
    ) -> R {
        f(
            core::ptr::from_ref(self).cast::<SocketAddrOpaque>(),
            SOCK_ADDR_LL_LEN,
        )
    }
}

/// Reads the interface index the kernel stored when the `AF_PACKET` socket was bound.
///
/// # Errors
///
/// Returns [`AfpacketError::NotBound`] when `fd` is not a bound `AF_PACKET` socket and
/// [`AfpacketError::Sys`] when the bound address cannot be read.
pub(crate) fn bound_if_index(fd: BorrowedFd<'_>) -> Result<i32> {
    let addr = net::getsockname(fd).map_err(io::Error::from)?;
    if addr.address_family() != net::AddressFamily::PACKET
        || addr.addr_len() < SOCK_ADDR_LL_INDEX_LEN
    {
        return Err(AfpacketError::NotBound);
    }

    // SAFETY: `addr` reports the `AF_PACKET` family and carries at least the leading
    // `SockAddrLlIndex` fields, which the kernel wrote using that layout.
    let bound = unsafe { core::ptr::read(addr.as_ptr().cast::<SockAddrLlIndex>()) };

    Ok(bound.if_index)
}

pub(crate) fn make_sockaddr_ll(if_index: i32, dst: [u8; ETH_ALEN]) -> SockAddrLl {
    let mut address = [0_u8; 8];
    address[..ETH_ALEN].copy_from_slice(&dst);

    SockAddrLl {
        family: net::AddressFamily::PACKET.as_raw(),
        protocol: ETH_PROTOCOL_IP,
        if_index,
        hatype: 0,
        packet_type: 0,
        hardware_addr_len: ETH_ALEN_U8,
        address,
    }
}

#[cfg(test)]
mod tests {
    use core::mem::size_of;

    use super::*;

    #[test]
    fn sockaddr_ll_matches_kernel_length() {
        // ARRANGE
        let expected = size_of::<SockAddrLl>();

        // ACT
        let length = usize::try_from(SOCK_ADDR_LL_LEN).expect("sockaddr_ll length fits usize");

        // ASSERT
        assert_eq!(length, expected);
    }

    #[test]
    fn getsockname_prefix_is_shorter_than_bind_sockaddr() {
        // ARRANGE
        let expected = size_of::<SockAddrLlIndex>();

        // ACT
        let prefix = usize::try_from(SOCK_ADDR_LL_INDEX_LEN).expect("prefix length fits usize");
        let bind = usize::try_from(SOCK_ADDR_LL_LEN).expect("sockaddr_ll length fits usize");

        // ASSERT
        assert_eq!(prefix, 8);
        assert_eq!(prefix, expected);
        assert!(prefix < bind);
    }

    #[test]
    fn make_sockaddr_ll_sets_protocol_index_and_address() {
        // ARRANGE
        let mac = [1, 2, 3, 4, 5, 6];

        // ACT
        let addr = make_sockaddr_ll(7, mac);

        // ASSERT
        assert_eq!(addr.family, net::AddressFamily::PACKET.as_raw());
        assert_eq!(addr.protocol, ETH_PROTOCOL_IP);
        assert_eq!(addr.if_index, 7_i32);
        assert_eq!(addr.hardware_addr_len, ETH_ALEN_U8);
        assert_eq!(addr.address[..ETH_ALEN], mac);
        assert_eq!(addr.address[ETH_ALEN..], [0, 0]);
    }
}
