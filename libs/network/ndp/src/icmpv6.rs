//! `ICMPv6` framing shared by every Neighbor Discovery message.

use core::net::Ipv6Addr;

use byte_access::write;
use ip::v6;

use crate::error::Result;

/// Offset of the `ICMPv6` checksum field.
pub(crate) const CHECKSUM: usize = 2;

/// Upper-layer protocol number of `ICMPv6`.
pub const NEXT_HEADER: u8 = 58;

/// Computes the `ICMPv6` checksum of `message` over the RFC 8200 section 8.1 pseudo-header.
#[must_use = "callers need the checksum"]
pub fn checksum(source: Ipv6Addr, destination: Ipv6Addr, message: &[u8]) -> u16 {
    v6::sum(source, destination, NEXT_HEADER, message)
}

/// Writes the `ICMPv6` checksum into the first `written` bytes of a message.
pub(crate) fn seal(
    written: &mut [u8],
    source: Ipv6Addr,
    destination: Ipv6Addr,
) -> Result<&mut [u8]> {
    let sum = checksum(source, destination, written);
    write::u16_be(written, CHECKSUM, sum)?;

    Ok(written)
}
