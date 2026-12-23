//! LUKS2 binary header parsing and serialization.

use core::ops::Range;
use core::str;

use sha2::{Digest as _, Sha256};

use crate::error::{Luks2Error as Error, Result};

const LUKS_MAGIC: [u8; 6] = [0x4c, 0x55, 0x4b, 0x53, 0xba, 0xbe];
const LUKS2_VERSION: u16 = 0x0002;
pub(crate) const BINARY_SIZE: usize = 4096;
pub(crate) const BINARY_SIZE_U64: u64 = 4096;
pub(crate) const DEFAULT_SIZE: u64 = 16 * 1024 * 1024;
const CHECKSUM_ALG: &str = "sha256";
pub(crate) const SHA256_LEN: usize = 32;
const CHECKSUM_OFFSET: usize = 376;

const MAGIC_OFFSET: usize = 0;
const MAGIC_END: usize = 6;
const VERSION_OFFSET: usize = 6;
const SIZE_OFFSET: usize = 8;
const SEQUENCE_ID_OFFSET: usize = 16;
const LABEL_OFFSET: usize = 24;
const LABEL_END: usize = 72;
const CHECKSUM_ALG_OFFSET: usize = 72;
const SALT_OFFSET: usize = 104;
const SALT_END: usize = 168;
const UUID_OFFSET: usize = 168;
const UUID_END: usize = 208;
const SUBSYSTEM_OFFSET: usize = 208;
const SUBSYSTEM_END: usize = 256;
const OFFSET_OFFSET: usize = 256;

/// On-disk LUKS2 binary header.
#[derive(Debug)]
pub(crate) struct Header {
    pub size: u64,
    pub sequence_id: u64,
    pub label: [u8; 48],
    pub salt: [u8; 64],
    pub uuid: [u8; 40],
    pub subsystem: [u8; 48],
    pub checksum: [u8; 64],
}

impl Header {
    /// Creates a new header for formatting a fresh LUKS2 volume.
    pub(crate) fn new(uuid_str: &str, label: &str) -> Result<Self> {
        let mut label_buf = [0_u8; 48];
        let label_bytes = label.as_bytes();
        let len = label_bytes.len().min(47);
        write_prefix(&mut label_buf, label_bytes, len)?;

        let mut uuid_buf = [0_u8; 40];
        let uuid_bytes = uuid_str.as_bytes();
        let size = uuid_bytes.len().min(40);
        write_prefix(&mut uuid_buf, uuid_bytes, size)?;

        let mut salt = [0_u8; 64];
        getrandom::fill(&mut salt).map_err(|_error| Error::Rng)?;

        Ok(Self {
            size: DEFAULT_SIZE,
            sequence_id: 1,
            label: label_buf,
            salt,
            uuid: uuid_buf,
            subsystem: [0_u8; 48],
            checksum: [0_u8; 64],
        })
    }

    /// Serializes the header to a 4096-byte buffer and computes its checksum.
    pub(crate) fn serialize(&mut self, is_primary: bool) -> Result<Vec<u8>> {
        let mut buf = vec![0_u8; BINARY_SIZE];

        write_field(&mut buf, MAGIC_OFFSET..MAGIC_END, &LUKS_MAGIC)?;
        byte_access::write::u16_be(&mut buf, VERSION_OFFSET, LUKS2_VERSION)
            .map_err(|_error| Error::InvalidField("header write out of bounds".into()))?;
        byte_access::write::u64_be(&mut buf, SIZE_OFFSET, self.size)
            .map_err(|_error| Error::InvalidField("header write out of bounds".into()))?;
        byte_access::write::u64_be(&mut buf, SEQUENCE_ID_OFFSET, self.sequence_id)
            .map_err(|_error| Error::InvalidField("header write out of bounds".into()))?;
        write_field(&mut buf, LABEL_OFFSET..LABEL_END, &self.label)?;
        let alg = CHECKSUM_ALG.as_bytes();
        let checksum_alg_end = CHECKSUM_ALG_OFFSET
            .checked_add(alg.len())
            .ok_or_else(|| Error::InvalidField("checksum algorithm range overflow".into()))?;
        write_field(&mut buf, CHECKSUM_ALG_OFFSET..checksum_alg_end, alg)?;
        write_field(&mut buf, SALT_OFFSET..SALT_END, &self.salt)?;
        write_field(&mut buf, UUID_OFFSET..UUID_END, &self.uuid)?;
        write_field(&mut buf, SUBSYSTEM_OFFSET..SUBSYSTEM_END, &self.subsystem)?;
        let offset = if is_primary { 0_u64 } else { self.size };
        byte_access::write::u64_be(&mut buf, OFFSET_OFFSET, offset)
            .map_err(|_error| Error::InvalidField("header write out of bounds".into()))?;

        fill_field(&mut buf, CHECKSUM_OFFSET..CHECKSUM_OFFSET + 64, 0)?;

        let hash = Sha256::digest(&buf);
        write_field(
            &mut buf,
            CHECKSUM_OFFSET..CHECKSUM_OFFSET + SHA256_LEN,
            hash.as_ref(),
        )?;
        write_prefix(&mut self.checksum, hash.as_ref(), SHA256_LEN)?;

        Ok(buf)
    }

    /// Parses a binary header from a 4096-byte buffer.
    pub(crate) fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < BINARY_SIZE {
            return Err(Error::InvalidField("header too short".into()));
        }

        if read_slice(data, MAGIC_OFFSET..MAGIC_END)? != LUKS_MAGIC {
            return Err(Error::InvalidMagic);
        }

        let version = byte_access::read::u16_be(data, VERSION_OFFSET)
            .map_err(|_error| Error::InvalidField("header slice out of bounds".into()))?;
        if version != LUKS2_VERSION {
            return Err(Error::UnsupportedVersion(version));
        }

        let header_size = byte_access::read::u64_be(data, SIZE_OFFSET)
            .map_err(|_error| Error::InvalidField("header slice out of bounds".into()))?;
        let sequence_id = byte_access::read::u64_be(data, SEQUENCE_ID_OFFSET)
            .map_err(|_error| Error::InvalidField("header slice out of bounds".into()))?;

        let label = read_fixed::<48>(data, LABEL_OFFSET..LABEL_END)?;
        let salt = read_fixed::<64>(data, SALT_OFFSET..SALT_END)?;
        let uuid = read_fixed::<40>(data, UUID_OFFSET..UUID_END)?;
        let subsystem = read_fixed::<48>(data, SUBSYSTEM_OFFSET..SUBSYSTEM_END)?;
        let checksum = read_fixed::<64>(data, CHECKSUM_OFFSET..CHECKSUM_OFFSET + 64)?;

        let mut verify_buf = read_slice(data, 0..BINARY_SIZE)?.to_vec();
        fill_field(&mut verify_buf, CHECKSUM_OFFSET..CHECKSUM_OFFSET + 64, 0)?;
        let computed_hash = Sha256::digest(&verify_buf);
        let computed: &[u8] = computed_hash.as_ref();
        if computed != &checksum[..SHA256_LEN] {
            return Err(Error::ChecksumMismatch);
        }

        Ok(Self {
            size: header_size,
            sequence_id,
            label,
            salt,
            uuid,
            subsystem,
            checksum,
        })
    }

    pub(crate) fn uuid_str(&self) -> &str {
        let end = self
            .uuid
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(self.uuid.len());

        self.uuid
            .get(..end)
            .and_then(|uuid| str::from_utf8(uuid).ok())
            .unwrap_or("")
    }
}

fn range_len(range: &Range<usize>, capacity: usize) -> Option<usize> {
    let len = range.end.checked_sub(range.start)?;
    if range.end > capacity {
        return None;
    }

    Some(len)
}

fn read_slice(data: &[u8], range: Range<usize>) -> Result<&[u8]> {
    let len = range_len(&range, data.len())
        .ok_or_else(|| Error::InvalidField("header slice out of bounds".into()))?;

    byte_access::read::bytes(data, range.start, len)
        .map_err(|_error| Error::InvalidField("header slice out of bounds".into()))
}

fn read_fixed<const N: usize>(data: &[u8], range: Range<usize>) -> Result<[u8; N]> {
    let len = range_len(&range, data.len())
        .ok_or_else(|| Error::InvalidField("header slice out of bounds".into()))?;
    if len != N {
        return Err(Error::InvalidField("slice size mismatch".into()));
    }

    byte_access::read::array::<N>(data, range.start)
        .map_err(|_error| Error::InvalidField("header slice out of bounds".into()))
}

fn write_field(buf: &mut [u8], range: Range<usize>, src: &[u8]) -> Result<()> {
    let len = range_len(&range, buf.len())
        .ok_or_else(|| Error::InvalidField("header write out of bounds".into()))?;
    if len != src.len() {
        return Err(Error::InvalidField("header write size mismatch".into()));
    }

    byte_access::write::bytes(buf, range.start, src)
        .map_err(|_error| Error::InvalidField("header write out of bounds".into()))
}

fn fill_field(buf: &mut [u8], range: Range<usize>, value: u8) -> Result<()> {
    let len = range_len(&range, buf.len())
        .ok_or_else(|| Error::InvalidField("header fill out of bounds".into()))?;

    byte_access::write::fill(buf, range.start, len, value)
        .map_err(|_error| Error::InvalidField("header fill out of bounds".into()))
}

fn write_prefix(dst: &mut [u8], src: &[u8], len: usize) -> Result<()> {
    let source = src
        .get(..len)
        .ok_or_else(|| Error::InvalidField("source prefix out of bounds".into()))?;

    byte_access::write::bytes(dst, 0, source)
        .map_err(|_error| Error::InvalidField("destination prefix out of bounds".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_new() {
        // ARRANGE
        let uuid = "12345678-1234-1234-1234-123456789abc";
        let label = "test-label";

        // ACT
        let header = Header::new(uuid, label).unwrap();

        // ASSERT
        assert_eq!(header.size, DEFAULT_SIZE);
        assert_eq!(header.sequence_id, 1);

        let label_str = str::from_utf8(&header.label)
            .unwrap()
            .trim_end_matches('\0');
        assert_eq!(label_str, label);

        assert_eq!(header.uuid_str(), uuid);

        assert!(!header.salt.iter().all(|&byte| byte == 0));
    }

    #[test]
    fn header_new_long_label_truncated() {
        // ARRANGE
        let uuid = "12345678-1234-1234-1234-123456789abc";
        let label = "a".repeat(100);

        // ACT
        let header = Header::new(uuid, &label).unwrap();

        // ASSERT
        let label_str = str::from_utf8(&header.label)
            .unwrap()
            .trim_end_matches('\0');
        assert_eq!(label_str.len(), 47);
    }

    #[test]
    fn serialize_parse_roundtrip_primary() {
        // ARRANGE
        let uuid = "12345678-1234-1234-1234-123456789abc";
        let label = "test-label";

        let mut header = Header::new(uuid, label).unwrap();

        // ACT
        let serialized = header.serialize(true).unwrap();

        // ASSERT
        assert_eq!(serialized.len(), BINARY_SIZE);

        // ACT
        let parsed = Header::parse(&serialized).unwrap();

        // ASSERT
        assert_eq!(parsed.size, header.size);
        assert_eq!(parsed.sequence_id, header.sequence_id);
        assert_eq!(parsed.uuid_str(), header.uuid_str());
        assert_eq!(parsed.label, header.label);
        assert_eq!(parsed.salt, header.salt);
    }

    #[test]
    fn serialize_parse_roundtrip_secondary() {
        // ARRANGE
        let uuid = "12345678-1234-1234-1234-123456789abc";
        let label = "test-label";

        let mut header = Header::new(uuid, label).unwrap();

        // ACT
        let serialized = header.serialize(false).unwrap();

        // ASSERT
        let parsed = Header::parse(&serialized).unwrap();

        assert_eq!(parsed.size, header.size);
    }

    #[test]
    fn header_magic() {
        // ARRANGE
        let uuid = "12345678-1234-1234-1234-123456789abc";
        let mut header = Header::new(uuid, "test").unwrap();

        // ACT
        let serialized = header.serialize(true).unwrap();

        // ASSERT
        assert_eq!(&serialized[0..6], &LUKS_MAGIC);
    }

    #[test]
    fn header_version() {
        // ARRANGE
        let uuid = "12345678-1234-1234-1234-123456789abc";
        let mut header = Header::new(uuid, "test").unwrap();

        // ACT
        let serialized = header.serialize(true).unwrap();

        // ASSERT
        let version = byte_access::read::u16_be(&serialized, VERSION_OFFSET).unwrap();
        assert_eq!(version, LUKS2_VERSION);
    }

    #[test]
    fn header_checksum_validation() {
        // ARRANGE
        let uuid = "12345678-1234-1234-1234-123456789abc";
        let mut header = Header::new(uuid, "test").unwrap();
        let mut serialized = header.serialize(true).unwrap();

        // ACT & ASSERT
        let result = Header::parse(&serialized);
        result.unwrap();

        // ARRANGE
        serialized[100] ^= 0xFF;

        // ACT & ASSERT
        let result = Header::parse(&serialized);
        assert!(matches!(result, Err(Error::ChecksumMismatch)));
    }

    #[test]
    fn header_checksum_corruption() {
        // ARRANGE
        let uuid = "12345678-1234-1234-1234-123456789abc";
        let mut header = Header::new(uuid, "test").unwrap();
        let mut serialized = header.serialize(true).unwrap();

        let checksum_start = CHECKSUM_OFFSET;
        serialized[checksum_start] ^= 0xFF;

        // ACT
        let result = Header::parse(&serialized);

        // ASSERT
        result.unwrap_err();
    }

    #[test]
    fn parse_invalid_magic() {
        // ARRANGE
        let uuid = "12345678-1234-1234-1234-123456789abc";
        let mut header = Header::new(uuid, "test").unwrap();
        let mut serialized = header.serialize(true).unwrap();

        serialized[0] = 0x00;
        serialized[1] = 0x00;

        // ACT
        let result = Header::parse(&serialized);

        // ASSERT
        assert!(matches!(result, Err(Error::InvalidMagic)));
    }

    #[test]
    fn parse_unsupported_version() {
        // ARRANGE
        let uuid = "12345678-1234-1234-1234-123456789abc";
        let mut header = Header::new(uuid, "test").unwrap();
        let mut serialized = header.serialize(true).unwrap();

        byte_access::write::u16_be(&mut serialized, VERSION_OFFSET, 1).unwrap();

        // ACT
        let result = Header::parse(&serialized);

        // ASSERT
        assert!(matches!(result, Err(Error::UnsupportedVersion(1))));
    }

    #[test]
    fn parse_too_short() {
        // ARRANGE
        let data = vec![0_u8; 100];

        // ACT
        let result = Header::parse(&data);

        // ASSERT
        result.unwrap_err();
    }

    #[test]
    fn uuid_str_various_lengths() {
        // ARRANGE & ACT
        let header = Header::new("abc", "test").unwrap();
        let long_uuid = "a".repeat(40);
        let long_header = Header::new(&long_uuid, "test").unwrap();
        let very_long_uuid = "a".repeat(50);
        let very_long_header = Header::new(&very_long_uuid, "test").unwrap();

        // ASSERT
        assert_eq!(header.uuid_str(), "abc");
        assert_eq!(long_header.uuid_str(), long_uuid);
        assert_eq!(very_long_header.uuid_str().len(), 40);
    }

    #[test]
    fn header_offset_field() {
        // ARRANGE
        let uuid = "12345678-1234-1234-1234-123456789abc";
        let mut header = Header::new(uuid, "test").unwrap();

        // ACT
        let serialized_primary = header.serialize(true).unwrap();

        // ASSERT
        let offset_primary = byte_access::read::u64_be(&serialized_primary, OFFSET_OFFSET).unwrap();
        assert_eq!(offset_primary, 0);

        // ACT
        let serialized_secondary = header.serialize(false).unwrap();

        // ASSERT
        let offset_secondary =
            byte_access::read::u64_be(&serialized_secondary, OFFSET_OFFSET).unwrap();
        assert_eq!(offset_secondary, DEFAULT_SIZE);
    }

    #[test]
    fn different_headers_different_checksums() {
        // ARRANGE
        let uuid1 = "12345678-1234-1234-1234-123456789abc";
        let uuid2 = "87654321-4321-4321-4321-cba987654321";

        let mut header1 = Header::new(uuid1, "test1").unwrap();
        let mut header2 = Header::new(uuid2, "test2").unwrap();

        // ACT
        let serialized1 = header1.serialize(true).unwrap();
        let serialized2 = header2.serialize(true).unwrap();

        // ASSERT
        let checksum1 = &serialized1[CHECKSUM_OFFSET..CHECKSUM_OFFSET + SHA256_LEN];
        let checksum2 = &serialized2[CHECKSUM_OFFSET..CHECKSUM_OFFSET + SHA256_LEN];

        assert_ne!(checksum1, checksum2);
    }

    #[test]
    fn checksum_algorithm_field() {
        // ARRANGE
        let uuid = "12345678-1234-1234-1234-123456789abc";
        let mut header = Header::new(uuid, "test").unwrap();

        // ACT
        let serialized = header.serialize(true).unwrap();

        // ASSERT
        let alg_bytes = &serialized[72..104];
        let alg_str = str::from_utf8(alg_bytes).unwrap().trim_end_matches('\0');
        assert_eq!(alg_str, CHECKSUM_ALG);
    }

    #[test]
    fn write_field_rejects_mismatched_lengths() {
        // ARRANGE
        let mut buffer = [0_u8; 4];

        // ACT
        let result = write_field(&mut buffer, 0..2, &[1, 2, 3]);

        // ASSERT
        assert!(
            matches!(result, Err(Error::InvalidField(field)) if field == "header write size mismatch")
        );
    }

    #[test]
    fn write_field_rejects_out_of_bounds_range() {
        // ARRANGE
        let mut buffer = [0_u8; 2];

        // ACT
        let result = write_field(&mut buffer, 0..3, &[1, 2, 3]);

        // ASSERT
        assert!(
            matches!(result, Err(Error::InvalidField(field)) if field == "header write out of bounds")
        );
    }

    #[test]
    fn read_fixed_rejects_size_mismatch() {
        // ARRANGE
        let data = [0_u8; 4];

        // ACT
        let result = read_fixed::<4>(&data, 0..2);

        // ASSERT
        assert!(
            matches!(result, Err(Error::InvalidField(field)) if field == "slice size mismatch")
        );
    }

    #[test]
    fn read_slice_rejects_out_of_bounds_range() {
        // ARRANGE
        let data = [0_u8; 2];

        // ACT
        let result = read_slice(&data, 0..3);

        // ASSERT
        assert!(
            matches!(result, Err(Error::InvalidField(field)) if field == "header slice out of bounds")
        );
    }

    #[test]
    fn read_slice_rejects_reversed_range() {
        // ARRANGE
        let data = [0_u8; 4];

        // ACT
        let result = read_slice(&data, Range { start: 3, end: 1 });

        // ASSERT
        assert!(
            matches!(result, Err(Error::InvalidField(field)) if field == "header slice out of bounds")
        );
    }

    #[test]
    fn fill_field_rejects_out_of_bounds_range() {
        // ARRANGE
        let mut dst = [0_u8; 2];

        // ACT
        let result = fill_field(&mut dst, 0..3, 0);

        // ASSERT
        assert!(
            matches!(result, Err(Error::InvalidField(field)) if field == "header fill out of bounds")
        );
    }
}
