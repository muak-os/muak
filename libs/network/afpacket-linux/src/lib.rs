//! `AF_PACKET`/`SOCK_DGRAM` IPv4 socket adapter that owns the descriptor and caches the bound interface index.

#![warn(missing_docs)]

pub mod error;

mod addr;

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};

use net_sys_linux::{device, index};
use netmodel::Name;
use rustix::net;

use crate::addr::{ETH_ALEN, bound_if_index, make_sockaddr_ll};
use crate::error::{AfpacketError, Result};

/// A bound `AF_PACKET` socket that owns its descriptor and remembers the bound interface index.
pub struct Socket {
    fd: OwnedFd,
    if_index: i32,
}

impl Socket {
    /// Wraps an already bound `AF_PACKET` descriptor and caches the interface index the kernel reports for it.
    ///
    /// # Errors
    ///
    /// Returns [`AfpacketError::NotBound`] when `fd` is not a bound `AF_PACKET` socket and
    /// [`AfpacketError::Sys`] when reading the bound address fails.
    pub(crate) fn from_fd(fd: OwnedFd) -> Result<Self> {
        let if_index = bound_if_index(fd.as_fd())?;

        Ok(Self { fd, if_index })
    }

    /// Sends `frame` to the link-layer destination `dst` on the bound interface.
    ///
    /// # Errors
    ///
    /// Returns [`AfpacketError::Sys`] when the send fails. [`std::io::ErrorKind::WouldBlock`] is a normal result for a
    /// non blocking socket.
    pub fn send(&self, frame: &[u8], dst: [u8; ETH_ALEN]) -> Result<usize> {
        let length = net::sendto(
            self.fd.as_fd(),
            frame,
            net::SendFlags::empty(),
            &make_sockaddr_ll(self.if_index, dst),
        )
        .map_err(io::Error::from)?;

        Ok(length)
    }

    /// Receives one frame into `buf`, returning the number of bytes read.
    ///
    /// # Errors
    ///
    /// Returns [`AfpacketError::Sys`] when the receive fails. [`std::io::ErrorKind::WouldBlock`] is a normal result for
    /// a non blocking socket.
    pub fn recv(&self, buf: &mut [u8]) -> Result<usize> {
        let (_flags, length) =
            net::recv(self.fd.as_fd(), buf, net::RecvFlags::empty()).map_err(io::Error::from)?;

        Ok(length)
    }
}

impl AsFd for Socket {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

impl AsRawFd for Socket {
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

/// Opens an `AF_PACKET`/`SOCK_DGRAM` socket bound to `link` and filtered to IPv4.
///
/// The returned socket keeps the interface index of `link`, so later sends and receives do not have to query it again.
///
/// # Errors
///
/// Returns [`AfpacketError::Sys`] when the link name cannot be applied or its index cannot be resolved,
/// [`AfpacketError::IndexOverflow`] when the interface index does not fit the `sockaddr_ll` index field,
/// [`AfpacketError::NotBound`] when the newly bound descriptor is not recognized as an `AF_PACKET` socket, and
/// [`AfpacketError::Sys`] again when socket creation or the interface bind fails.
pub fn open(link: &Name) -> Result<Socket> {
    let fd = net::socket_with(
        net::AddressFamily::PACKET,
        net::SocketType::DGRAM,
        net::SocketFlags::NONBLOCK | net::SocketFlags::CLOEXEC,
        Some(net::eth::IP),
    )
    .map_err(io::Error::from)?;

    device::bind(fd.as_fd(), link.as_str())?;

    let index = index::resolve(link)?;
    let index = i32::try_from(index).map_err(|_error| AfpacketError::IndexOverflow)?;

    net::bind(fd.as_fd(), &make_sockaddr_ll(index, [0_u8; ETH_ALEN])).map_err(io::Error::from)?;

    Socket::from_fd(fd)
}

#[cfg(test)]
mod tests {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn from_fd_rejects_descriptor_that_is_not_a_bound_packet_socket() {
        // ARRANGE
        let (stream, _peer) = UnixStream::pair().expect("unix socket pair should open");
        let fd = OwnedFd::from(stream);

        // ACT
        let result = Socket::from_fd(fd);

        // ASSERT
        assert!(matches!(result, Err(AfpacketError::NotBound)));
    }
}
