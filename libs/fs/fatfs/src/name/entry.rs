//! 32-byte FAT directory entry encoding.

use super::{lfn, short};
use crate::error::Result;
use crate::types::{ATTR_DIRECTORY, ATTR_VOLUME_ID};

/// Length in bytes of one directory entry on disk.
pub(crate) const LEN: u64 = 32;

/// Bytes in one directory entry.
pub(crate) const BYTES: usize = 32;
// Bytes in the `.` and `..` entry pair.
const DOT_BYTES: usize = 64;
// Fixed creation, access and write date: 1980-01-01, the FAT epoch.
const FIXED_DATE: u16 = 0x0021;
// Fixed creation, access and write time: 00:00:00.
const FIXED_TIME: u16 = 0;

/// Yields the directory entry bytes of `name` using its allocated 8.3 alias.
pub(crate) fn entries<'a>(
    name: &'a str,
    alias: &'a [u8; short::NAME_LEN],
    attr: u8,
    cluster: u32,
    size: u32,
) -> impl Iterator<Item = Result<[u8; BYTES]>> + 'a {
    (!short::fits(alias, name))
        .then(|| lfn::fragments(name, lfn::checksum(alias)))
        .into_iter()
        .flatten()
        .chain(core::iter::once(entry(alias, attr, cluster, size)))
}

/// Predicts the number of bytes `entries` yields for `name`.
pub(crate) fn bytes_len(name: &str, alias: &[u8; short::NAME_LEN]) -> u64 {
    if short::fits(alias, name) {
        return LEN;
    }

    let Some(fragments) = lfn::fragment_count(name).checked_add(1) else {
        return LEN;
    };

    match LEN.checked_mul(fragments) {
        Some(bytes) => bytes,
        None => LEN,
    }
}

/// Encodes the `.` and `..` entries of a directory.
pub(crate) fn dot_entries(me: u32, parent: u32) -> Result<[u8; DOT_BYTES]> {
    let mut entries = [0_u8; DOT_BYTES];
    let dot = entry(&dotted(b"."), ATTR_DIRECTORY, me, 0)?;
    let dotdot = entry(&dotted(b".."), ATTR_DIRECTORY, parent, 0)?;
    byte_access::write::bytes(&mut entries, 0, &dot)?;
    byte_access::write::bytes(&mut entries, BYTES, &dotdot)?;

    Ok(entries)
}

/// Encodes the volume label entry of the root directory.
pub(crate) fn volume_label(label: &[u8; short::NAME_LEN]) -> Result<[u8; BYTES]> {
    entry(label, ATTR_VOLUME_ID, 0, 0)
}

fn entry(name: &[u8; short::NAME_LEN], attr: u8, cluster: u32, size: u32) -> Result<[u8; BYTES]> {
    let mut encoded = [0_u8; BYTES];
    byte_access::write::bytes(&mut encoded, 0, name)?;
    byte_access::write::byte(&mut encoded, 11, attr)?;
    byte_access::write::u16_le(&mut encoded, 14, FIXED_TIME)?;
    byte_access::write::u16_le(&mut encoded, 16, FIXED_DATE)?;
    byte_access::write::u16_le(&mut encoded, 18, FIXED_DATE)?;
    byte_access::write::u16_le(
        &mut encoded,
        20,
        u16::try_from(cluster >> 16_u32).unwrap_or(0),
    )?;
    byte_access::write::u16_le(&mut encoded, 22, FIXED_TIME)?;
    byte_access::write::u16_le(&mut encoded, 24, FIXED_DATE)?;
    byte_access::write::u16_le(
        &mut encoded,
        26,
        u16::try_from(cluster & 0xFFFF).unwrap_or(0),
    )?;
    byte_access::write::u32_le(&mut encoded, 28, size)?;

    Ok(encoded)
}

fn dotted(name: &[u8]) -> [u8; short::NAME_LEN] {
    let mut alias = [b' '; short::NAME_LEN];
    for (slot, &byte) in alias.iter_mut().zip(name) {
        *slot = byte;
    }

    alias
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;

    use super::*;
    use crate::name::alias::Allocator;
    use crate::types::ATTR_ARCHIVE;

    fn alias(name: &str) -> [u8; short::NAME_LEN] {
        let mut words = [0_u64; 2];
        let mut sorted = [0_u64; 2];

        Allocator::new(&mut words, &mut sorted)
            .assign(name)
            .expect("alias must be assigned")
    }

    #[test]
    fn short_entries_carry_a_valid_timestamp() {
        // ARRANGE
        let encoded = entry(&alias("CONFIG.TXT"), ATTR_ARCHIVE, 0, 0).expect("entry must encode");

        // ACT
        let dates = [
            byte_access::read::u16_le(&encoded, 16).unwrap(),
            byte_access::read::u16_le(&encoded, 18).unwrap(),
            byte_access::read::u16_le(&encoded, 24).unwrap(),
        ];
        let times = [
            byte_access::read::u16_le(&encoded, 14).unwrap(),
            byte_access::read::u16_le(&encoded, 22).unwrap(),
        ];

        // ASSERT
        assert_eq!(dates, [FIXED_DATE; 3], "creation, access and write dates");
        assert_eq!(times, [FIXED_TIME; 2], "creation and write times");
        for date in dates {
            assert_eq!((date >> 5_u16) & 0xF, 1, "month must be January");
            assert_eq!(date & 0x1F, 1, "day must be the first");
        }
    }

    #[test]
    fn short_entries_split_high_cluster_bits() {
        // ARRANGE
        let cluster = 0x0001_2345_u32;

        // ACT
        let encoded = entry(&alias("a.bin"), ATTR_ARCHIVE, cluster, 7).expect("entry must encode");

        // ASSERT
        assert_eq!(
            byte_access::read::u16_le(&encoded, 20).unwrap(),
            0x0001,
            "first cluster high word"
        );
        assert_eq!(
            byte_access::read::u16_le(&encoded, 26).unwrap(),
            0x2345,
            "first cluster low word"
        );
        assert_eq!(
            byte_access::read::u32_le(&encoded, 28).unwrap(),
            7,
            "file size"
        );
    }

    #[test]
    fn dot_entries_point_at_the_directory_and_its_parent() {
        // ARRANGE
        let entries = dot_entries(9, 2).expect("dot entries must encode");

        // ACT
        let (dot, dotdot) = entries.split_at(BYTES);

        // ASSERT
        assert_eq!(dot.get(..3), Some(&b".  "[..]), "`.` name");
        assert_eq!(dotdot.get(..3), Some(&b".. "[..]), "`..` name");
        assert_eq!(dot.get(11), Some(&ATTR_DIRECTORY), "`.` attribute");
        assert_eq!(dotdot.get(11), Some(&ATTR_DIRECTORY), "`..` attribute");
        assert_eq!(
            byte_access::read::u16_le(dot, 26).unwrap(),
            9,
            "`.` points at itself"
        );
        assert_eq!(
            byte_access::read::u16_le(dotdot, 26).unwrap(),
            2,
            "`..` points at the parent"
        );
    }

    #[test]
    fn label_entries_use_the_volume_id_attribute() {
        // ARRANGE
        let label = crate::types::VolumeLabel::DEFAULT;

        // ACT
        let encoded = volume_label(label.as_bytes()).expect("label entry must encode");

        // ASSERT
        assert_eq!(
            encoded.get(..11),
            Some(&label.as_bytes()[..]),
            "label bytes"
        );
        assert_eq!(encoded.get(11), Some(&ATTR_VOLUME_ID), "attribute");
        assert_eq!(
            byte_access::read::u32_le(&encoded, 28).unwrap(),
            0,
            "no size"
        );
        assert_eq!(
            byte_access::read::u16_le(&encoded, 26).unwrap(),
            0,
            "no cluster"
        );
    }

    #[test]
    fn entry_len_matches_the_encoded_bytes() {
        // ARRANGE
        let cases = [
            ("CONFIG.TXT", false),
            ("config.txt", false),
            ("act-led.dtbo", true),
            ("File with very long filename.ext", true),
        ];

        // ACT / ASSERT
        for (name, wants_lfn) in cases {
            let short = alias(name);

            let encoded: Vec<[u8; BYTES]> = entries(name, &short, ATTR_ARCHIVE, 2, 0)
                .collect::<Result<_>>()
                .expect("entries must encode");
            let byte_count = encoded.len().checked_mul(BYTES).expect("entry bytes fit");
            let len = u64::try_from(byte_count).unwrap_or(u64::MAX);
            assert_eq!(len, bytes_len(name, &short), "length of {name}");
            assert_eq!(encoded.len() > 1, wants_lfn, "LFN of {name}");
        }
    }
}
