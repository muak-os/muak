//! IPv4 header construction and parsing, as defined by RFC 791.

use core::net::Ipv4Addr;

use byte_access::Writer;

use crate::checksum;
use crate::error::{IpError, Result};

/// Length of an IPv4 header without options.
pub(crate) const IPV4_LEN: usize = 20;

const IPV4_VERSION_IHL: u8 = 0x45;
const IPV4_TTL: u8 = 64;
const IPV4_FLAG_DONT_FRAGMENT: u16 = 0x4000;
const CHECKSUM_OFFSET: usize = 10;

/// IPv4 header fields needed to locate and identify the payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Header length in bytes, options included.
    pub ihl: usize,
    /// Payload protocol number.
    pub protocol: u8,
    /// Total datagram length declared by the header, header included.
    pub total_len: usize,
    /// Source address.
    pub src: Ipv4Addr,
    /// Destination address.
    pub dst: Ipv4Addr,
}

/// Writes a 20 byte IPv4 header at the start of `buf` and returns it.
///
/// # Errors
///
/// Returns [`IpError::TooSmall`] when `buf` cannot hold a header and [`IpError::LengthOverflow`] when the declared
/// total length exceeds [`u16::MAX`].
pub fn build(
    src: Ipv4Addr,
    dst: Ipv4Addr,
    protocol: u8,
    payload_len: usize,
    buf: &mut [u8],
) -> Result<&mut [u8]> {
    let head = buf.get_mut(..IPV4_LEN).ok_or(IpError::TooSmall(IPV4_LEN))?;
    let total_len = IPV4_LEN.saturating_add(payload_len);
    let total_len =
        u16::try_from(total_len).map_err(|_error| IpError::LengthOverflow(total_len))?;

    let mut writer = Writer::new(head);
    writer.write_u8(IPV4_VERSION_IHL)?;
    writer.write_u8(0)?;
    writer.write_u16_be(total_len)?;
    writer.write_u16_be(0)?;
    writer.write_u16_be(IPV4_FLAG_DONT_FRAGMENT)?;
    writer.write_u8(IPV4_TTL)?;
    writer.write_u8(protocol)?;
    writer.write_u16_be(0)?;
    writer.write_bytes(&src.octets())?;
    writer.write_bytes(&dst.octets())?;
    let head = writer.finish();

    let ip_checksum = checksum::sum(head);
    byte_access::write::u16_be(head, CHECKSUM_OFFSET, ip_checksum)?;

    Ok(head)
}

/// Parses the IPv4 header at the start of `buf`.
///
/// # Errors
///
/// Returns [`IpError::Truncated`] when `buf` is shorter than the minimum header or than the declared total length, and
/// [`IpError::BadIhl`] when the IHL field is below the minimum header length or the IHL-derived extent does not fit the
/// buffer. A declared total length below the header length is reported as [`IpError::Truncated`] as well.
pub fn parse(buf: &[u8]) -> Result<Header> {
    if buf.len() < IPV4_LEN {
        return Err(IpError::Truncated(buf.len(), IPV4_LEN));
    }
    let ihl = usize::from(byte_access::read::byte(buf, 0)? & 0x0F).saturating_mul(4);
    if ihl < IPV4_LEN || buf.len() < ihl {
        return Err(IpError::BadIhl(ihl));
    }
    let total_len = usize::from(byte_access::read::u16_be(buf, 2)?);
    if total_len < ihl {
        return Err(IpError::Truncated(total_len, ihl));
    }
    if total_len > buf.len() {
        return Err(IpError::Truncated(buf.len(), total_len));
    }

    Ok(Header {
        ihl,
        protocol: byte_access::read::byte(buf, 9)?,
        total_len,
        src: Ipv4Addr::from(byte_access::read::array::<4>(buf, 12)?),
        dst: Ipv4Addr::from(byte_access::read::array::<4>(buf, 16)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::{Addr, udp};

    #[test]
    fn parse_returns_protocol_length_and_addresses() {
        // ARRANGE
        let src = Addr {
            ip: Ipv4Addr::new(10, 0, 0, 2),
            port: 68,
        };
        let dst = Addr {
            ip: Ipv4Addr::BROADCAST,
            port: 67,
        };
        let payload = b"payload";
        let mut buf = [0_u8; 64];
        let frame = udp::wrap(payload, src, dst, &mut buf).expect("wrap writes the frame");

        // ACT
        let header = parse(frame).expect("parse reads a wrapped frame");

        // ASSERT
        assert_eq!(header.ihl, IPV4_LEN);
        assert_eq!(header.protocol, 17);
        assert_eq!(
            header.total_len,
            IPV4_LEN
                .saturating_add(udp::HEADER_LEN)
                .saturating_add(payload.len())
        );
        assert_eq!(header.src, src.ip);
        assert_eq!(header.dst, dst.ip);
    }

    #[test]
    fn parse_accepts_non_udp_header() {
        // ARRANGE
        let src = Ipv4Addr::new(10, 0, 0, 1);
        let dst = Ipv4Addr::new(10, 0, 0, 2);
        let mut buf = [0_u8; IPV4_LEN];
        let written = build(src, dst, 1, 0, &mut buf).expect("build writes a header");

        // ACT
        let header = parse(written).expect("parse accepts a non-UDP datagram with no payload");

        // ASSERT
        assert_eq!(header.protocol, 1);
        assert_eq!(header.total_len, IPV4_LEN);
    }

    #[test]
    fn parse_rejects_total_length_below_ihl() {
        // ARRANGE
        let src = Ipv4Addr::new(10, 0, 0, 1);
        let dst = Ipv4Addr::new(10, 0, 0, 2);
        let mut buf = [0_u8; IPV4_LEN];
        build(src, dst, 17, 0, &mut buf).expect("build writes a header");
        let total_length = buf.get_mut(2..4).expect("header has a total length field");
        total_length.copy_from_slice(&10_u16.to_be_bytes());

        // ACT
        let result = parse(&buf);

        // ASSERT
        assert_eq!(result, Err(IpError::Truncated(10, IPV4_LEN)));
    }
}
