//! Fixed `DHCPv4` header construction and field extraction (RFC 2131).

use core::net::Ipv4Addr;

use byte_access::error::ByteAccessError;

use super::{BOOTREQUEST, FLAG_BROADCAST, MAGIC_COOKIE, field};
use crate::error::{self, DhcpProtoError, Result};

const HTYPE_ETHERNET: u8 = 1;
const HLEN_ETHERNET: u8 = 6;

/// Size of the fixed header plus the magic cookie.
pub const LEN: usize = field::HEADER_LEN.saturating_add(MAGIC_COOKIE.len());

/// Writes the fixed header and magic cookie with an explicit `ciaddr` and `flags`.
///
/// # Errors
///
/// Returns [`DhcpProtoError::MessageTooLong`] with the required byte count when `buf` is shorter than [`LEN`].
pub fn build_with(
    buf: &mut [u8],
    xid: u32,
    mac: [u8; 6],
    ciaddr: Ipv4Addr,
    flags: u16,
) -> Result<&mut [u8]> {
    let capacity = buf.len();
    let Some(out) = buf.get_mut(..LEN) else {
        return Err(DhcpProtoError::MessageTooLong {
            required: LEN,
            capacity,
        });
    };
    out.fill(0);
    write_fields(out, xid, mac, ciaddr, flags)
        .map_err(|failure| error::from_write(failure, capacity))?;

    Ok(out)
}

/// Writes the fixed header and magic cookie with `ciaddr` zero and the broadcast flag set.
///
/// # Errors
///
/// Returns [`DhcpProtoError::MessageTooLong`] with the required byte count when `buf` is shorter than [`LEN`].
pub fn build(buf: &mut [u8], xid: u32, mac: [u8; 6]) -> Result<&mut [u8]> {
    build_with(buf, xid, mac, Ipv4Addr::UNSPECIFIED, FLAG_BROADCAST)
}

/// Writes the fixed header and magic cookie with `ciaddr` zero and the broadcast flag cleared.
///
/// # Errors
///
/// Returns [`DhcpProtoError::MessageTooLong`] with the required byte count when `buf` is shorter than [`LEN`].
pub fn build_unicast(buf: &mut [u8], xid: u32, mac: [u8; 6]) -> Result<&mut [u8]> {
    build_with(buf, xid, mac, Ipv4Addr::UNSPECIFIED, 0)
}

/// Extracts `yiaddr` from a raw DHCP message, reading `0` for missing bytes.
#[must_use = "the address is the result of parsing"]
pub fn yiaddr(buf: &[u8]) -> Ipv4Addr {
    Ipv4Addr::new(
        byte_access::read::byte(buf, field::YIADDR).unwrap_or(0),
        byte_access::read::byte(buf, field::YIADDR + 1).unwrap_or(0),
        byte_access::read::byte(buf, field::YIADDR + 2).unwrap_or(0),
        byte_access::read::byte(buf, field::YIADDR + 3).unwrap_or(0),
    )
}

fn write_fields(
    out: &mut [u8],
    xid: u32,
    mac: [u8; 6],
    ciaddr: Ipv4Addr,
    flags: u16,
) -> core::result::Result<(), ByteAccessError> {
    byte_access::write::byte(out, field::OP, BOOTREQUEST)?;
    byte_access::write::byte(out, field::HTYPE, HTYPE_ETHERNET)?;
    byte_access::write::byte(out, field::HLEN, HLEN_ETHERNET)?;
    byte_access::write::byte(out, field::HOPS, 0)?;
    byte_access::write::u32_be(out, field::XID, xid)?;
    byte_access::write::bytes(out, field::CIADDR, &ciaddr.octets())?;
    byte_access::write::u16_be(out, field::FLAGS, flags)?;
    byte_access::write::bytes(out, field::CHADDR, &mac)?;
    byte_access::write::bytes(out, field::HEADER_LEN, &MAGIC_COOKIE)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX_MESSAGE_LEN: usize = 1500;
    const MAC: [u8; 6] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x01];

    #[test]
    fn build_length() {
        // ARRANGE
        let mut buf = [0_u8; MAX_MESSAGE_LEN];

        // ACT
        let header = build(&mut buf, 0x1234_5678, MAC).expect("header fits");

        // ASSERT
        assert_eq!(header.len(), LEN);
    }

    #[test]
    fn build_fields() {
        // ARRANGE
        let mut buf = [0_u8; MAX_MESSAGE_LEN];

        // ACT
        let header = build(&mut buf, 0xDEAD_BEEF, MAC).expect("header fits");

        // ASSERT
        assert_eq!(
            byte_access::read::byte(header, field::OP).expect("header has op"),
            BOOTREQUEST
        );
        assert_eq!(
            byte_access::read::byte(header, field::HTYPE).expect("header has htype"),
            HTYPE_ETHERNET
        );
        assert_eq!(
            byte_access::read::byte(header, field::HLEN).expect("header has hlen"),
            HLEN_ETHERNET
        );
        assert_eq!(
            byte_access::read::byte(header, field::HOPS).expect("header has hops"),
            0
        );
        assert_eq!(
            header.get(field::XID..field::XID + 4),
            Some(&0xDEAD_BEEF_u32.to_be_bytes()[..])
        );
        assert_eq!(header.get(field::CHADDR..field::CHADDR + 6), Some(&MAC[..]));
        assert_eq!(
            header.get(field::HEADER_LEN..field::HEADER_LEN + 4),
            Some(&MAGIC_COOKIE[..])
        );
    }

    #[test]
    fn build_with_writes_ciaddr() {
        // ARRANGE
        let mut buf = [0_u8; MAX_MESSAGE_LEN];
        let assigned = Ipv4Addr::new(10, 0, 0, 50);

        // ACT
        let header = build_with(&mut buf, 1, MAC, assigned, 0).expect("header fits");

        // ASSERT
        assert_eq!(
            header.get(field::CIADDR..field::CIADDR + 4),
            Some(&assigned.octets()[..])
        );
    }

    #[test]
    fn build_with_writes_given_flags() {
        // ARRANGE
        let mut buf = [0_u8; MAX_MESSAGE_LEN];

        // ACT
        let header = build_with(&mut buf, 1, MAC, Ipv4Addr::UNSPECIFIED, FLAG_BROADCAST)
            .expect("header fits");

        // ASSERT
        assert_eq!(
            header.get(field::FLAGS..field::FLAGS + 2),
            Some(&FLAG_BROADCAST.to_be_bytes()[..])
        );
    }

    #[test]
    fn build_sets_broadcast_flag() {
        // ARRANGE
        let mut buf = [0_u8; MAX_MESSAGE_LEN];

        // ACT
        let header = build(&mut buf, 1, [0; 6]).expect("header fits");

        // ASSERT
        assert_eq!(
            byte_access::read::u16_be(header, field::FLAGS).expect("header has flags"),
            FLAG_BROADCAST
        );
    }

    #[test]
    fn build_unicast_clears_broadcast_flag() {
        // ARRANGE
        let mut buf = [0_u8; MAX_MESSAGE_LEN];

        // ACT
        let header = build_unicast(&mut buf, 1, [0; 6]).expect("header fits");

        // ASSERT
        assert_eq!(
            byte_access::read::u16_be(header, field::FLAGS).expect("header has flags"),
            0
        );
    }

    #[test]
    fn build_clears_reused_buffer() {
        // ARRANGE
        let mut buf = [0xAA_u8; 300];
        let secs = 8..10;
        let ciaddr = 12..16;
        let yiaddr = 16..20;

        // ACT
        let header = build(&mut buf, 0x1234, MAC).expect("header fits");

        // ASSERT
        assert!(
            header
                .get(secs)
                .is_some_and(|slot| slot.iter().all(|byte| *byte == 0))
        );
        assert!(
            header
                .get(ciaddr)
                .is_some_and(|slot| slot.iter().all(|byte| *byte == 0))
        );
        assert!(
            header
                .get(yiaddr)
                .is_some_and(|slot| slot.iter().all(|byte| *byte == 0))
        );
    }

    #[test]
    fn build_rejects_short_buffer() {
        // ARRANGE
        let mut buf = [0_u8; LEN - 1];

        // ACT
        let result = build(&mut buf, 1, MAC);

        // ASSERT
        let Err(DhcpProtoError::MessageTooLong { required, capacity }) = result else {
            panic!("expected MessageTooLong");
        };
        assert_eq!(required, LEN);
        assert_eq!(capacity, LEN - 1);
    }

    #[test]
    fn yiaddr_extraction() {
        // ARRANGE
        let mut buf = [0_u8; MAX_MESSAGE_LEN];
        let header = build(&mut buf, 1, MAC).expect("header fits");
        let assigned = Ipv4Addr::new(10, 0, 0, 42);
        let slot = header
            .get_mut(field::YIADDR..field::YIADDR + 4)
            .expect("header has a yiaddr field");
        slot.copy_from_slice(&assigned.octets());

        // ACT
        let result = yiaddr(header);

        // ASSERT
        assert_eq!(result, assigned);
    }

    #[test]
    fn yiaddr_partial_field_zero_fills_missing_bytes() {
        // ARRANGE
        let mut buf = [0_u8; field::YIADDR + 1];
        buf[field::YIADDR] = 10;

        // ACT
        let result = yiaddr(&buf);

        // ASSERT
        assert_eq!(result, Ipv4Addr::new(10, 0, 0, 0));
    }
}
