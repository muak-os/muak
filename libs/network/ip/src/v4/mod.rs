//! IPv4 datagram framing, as defined by RFC 791.

pub mod header;
pub mod udp;

use core::net::Ipv4Addr;

/// A UDP endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Addr {
    /// Endpoint address.
    pub ip: Ipv4Addr,
    /// Endpoint port.
    pub port: u16,
}
