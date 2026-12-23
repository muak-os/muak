//! GPT header wire format: parsing and encoding with CRC validation.

use core::ops::Range;

use super::error::{GptError, Result};
use super::table::geometry::validate_sector_size;
use super::units::{Lba, SectorCount};

/// Size of the GPT header in bytes (the CRC-protected region).
pub(crate) const GPT_SIZE: usize = 92;

// GPT header field offsets within the 92-byte header.
const HDR_SIGNATURE: Range<usize> = 0..8;
const HDR_REVISION: Range<usize> = 8..12;
const HDR_SIZE: Range<usize> = 12..16;
const HDR_CRC: Range<usize> = 16..20;
const HDR_CURRENT_LBA: Range<usize> = 24..32;
const HDR_BACKUP_LBA: Range<usize> = 32..40;
const HDR_FIRST_USABLE: Range<usize> = 40..48;
const HDR_LAST_USABLE: Range<usize> = 48..56;
const HDR_DISK_GUID: Range<usize> = 56..72;
const HDR_ENTRIES_LBA: Range<usize> = 72..80;
const HDR_ENTRIES_COUNT: Range<usize> = 80..84;
const HDR_ENTRY_SIZE: Range<usize> = 84..88;
const HDR_ENTRIES_CRC: Range<usize> = 88..92;

/// The decoded fields of a GPT header.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Gpt {
    /// LBA where the primary partition entries array starts.
    pub entries_lba: Lba,
    /// First LBA usable by partitions.
    pub first_usable_lba: Lba,
    /// Last LBA usable by partitions.
    pub last_usable_lba: Lba,
    /// GUID identifying the disk.
    pub disk_guid: [u8; 16],
    /// Number of partition entry slots.
    pub entries_count: u32,
    /// Size in bytes of each partition entry.
    pub entries_size: u32,
}

impl Gpt {
    /// Parses a 512-byte GPT header sector, returning the header and the recorded entries CRC.
    ///
    /// # Errors
    ///
    /// Returns an error when the signature, revision, size, or header CRC is invalid.
    #[cfg(feature = "alloc")]
    pub(crate) fn parse(sector: &[u8; 512]) -> Result<(Self, u32)> {
        let signature = field(sector, HDR_SIGNATURE)?;
        if signature != b"EFI PART" {
            return Err(GptError::InvalidSignature);
        }

        let revision = le_u32(sector, HDR_REVISION)?;
        if revision < 0x0001_0000 {
            return Err(GptError::UnsupportedRevision(revision));
        }

        let header_size = le_u32(sector, HDR_SIZE)?;
        if header_size < u32::try_from(GPT_SIZE).unwrap_or(0) {
            return Err(GptError::HeaderTooSmall(header_size));
        }

        let header_crc = le_u32(sector, HDR_CRC)?;
        let mut crc_buffer = [0_u8; GPT_SIZE];
        crc_buffer.copy_from_slice(field(sector, 0..GPT_SIZE)?);
        if let Some(crc) = crc_buffer.get_mut(HDR_CRC) {
            crc.copy_from_slice(&[0_u8; 4]);
        }
        let computed_crc = crc32fast::hash(&crc_buffer);
        if computed_crc != header_crc {
            return Err(GptError::HeaderCrc {
                expected: computed_crc,
                actual: header_crc,
            });
        }

        let disk_guid_bytes = field(sector, HDR_DISK_GUID)?;
        let mut disk_guid = [0_u8; 16];
        disk_guid.copy_from_slice(disk_guid_bytes);

        let header = Self {
            entries_lba: Lba::new(le_u64(sector, HDR_ENTRIES_LBA)?),
            first_usable_lba: Lba::new(le_u64(sector, HDR_FIRST_USABLE)?),
            last_usable_lba: Lba::new(le_u64(sector, HDR_LAST_USABLE)?),
            disk_guid,
            entries_count: le_u32(sector, HDR_ENTRIES_COUNT)?,
            entries_size: le_u32(sector, HDR_ENTRY_SIZE)?,
        };

        Ok((header, le_u32(sector, HDR_ENTRIES_CRC)?))
    }

    /// Encodes a full 512-byte GPT header sector for the primary or backup copy.
    ///
    /// # Errors
    ///
    /// Returns an error when the sector size is smaller than 512 bytes or the
    /// header geometry overflows the disk.
    #[must_use = "callers need the encoded sector to write the header"]
    pub(crate) fn encode(
        &self,
        backup: bool,
        sector_count: u64,
        sector_size: u64,
        entries_crc: u32,
    ) -> Result<[u8; 512]> {
        validate_sector_size(sector_size)?;
        let sector_count = SectorCount::new(sector_count);
        let last_lba = sector_count
            .checked_sub(SectorCount::new(1))
            .map(|lba| Lba::new(lba.get()))
            .ok_or(GptError::DiskTooSmall {
                sectors: sector_count.get(),
            })?;
        let mut header = [0_u8; GPT_SIZE];
        put(&mut header, HDR_SIGNATURE, b"EFI PART");
        put(&mut header, HDR_REVISION, &0x0001_0000_u32.to_le_bytes());
        put(
            &mut header,
            HDR_SIZE,
            &u32::try_from(GPT_SIZE).unwrap_or(0).to_le_bytes(),
        );

        let (current_lba, backup_lba) = if backup {
            (last_lba, Lba::new(1))
        } else {
            (Lba::new(1), last_lba)
        };
        put(
            &mut header,
            HDR_CURRENT_LBA,
            &current_lba.get().to_le_bytes(),
        );
        put(&mut header, HDR_BACKUP_LBA, &backup_lba.get().to_le_bytes());
        put(
            &mut header,
            HDR_FIRST_USABLE,
            &self.first_usable_lba.get().to_le_bytes(),
        );
        put(
            &mut header,
            HDR_LAST_USABLE,
            &self.last_usable_lba.get().to_le_bytes(),
        );
        put(&mut header, HDR_DISK_GUID, &self.disk_guid);

        let entries_lba = if backup {
            let entries_bytes = u64::from(self.entries_count)
                .checked_mul(u64::from(self.entries_size))
                .ok_or(GptError::EntriesLbaOverflow)?;
            let entries_sectors = SectorCount::new(entries_bytes.div_ceil(sector_size));
            last_lba
                .checked_sub(entries_sectors)
                .ok_or(GptError::DiskTooSmall {
                    sectors: sector_count.get(),
                })?
        } else {
            self.entries_lba
        };
        put(
            &mut header,
            HDR_ENTRIES_LBA,
            &entries_lba.get().to_le_bytes(),
        );
        put(
            &mut header,
            HDR_ENTRIES_COUNT,
            &self.entries_count.to_le_bytes(),
        );
        put(
            &mut header,
            HDR_ENTRY_SIZE,
            &self.entries_size.to_le_bytes(),
        );
        put(&mut header, HDR_ENTRIES_CRC, &entries_crc.to_le_bytes());

        let header_crc = crc32fast::hash(&header);
        put(&mut header, HDR_CRC, &header_crc.to_le_bytes());

        let mut sector = [0_u8; 512];
        if let Some(dst) = sector.get_mut(..GPT_SIZE) {
            dst.copy_from_slice(&header);
        }

        Ok(sector)
    }
}

#[cfg(feature = "alloc")]
fn field(sector: &[u8; 512], range: Range<usize>) -> Result<&[u8]> {
    sector.get(range).ok_or(GptError::HeaderTruncated)
}

#[cfg(feature = "alloc")]
fn le_u32(sector: &[u8; 512], range: Range<usize>) -> Result<u32> {
    let bytes: [u8; 4] = field(sector, range)?
        .try_into()
        .map_err(|_err| GptError::HeaderTruncated)?;

    Ok(u32::from_le_bytes(bytes))
}

#[cfg(feature = "alloc")]
fn le_u64(sector: &[u8; 512], range: Range<usize>) -> Result<u64> {
    let bytes: [u8; 8] = field(sector, range)?
        .try_into()
        .map_err(|_err| GptError::HeaderTruncated)?;

    Ok(u64::from_le_bytes(bytes))
}

fn put(header: &mut [u8; GPT_SIZE], range: Range<usize>, bytes: &[u8]) {
    if let Some(dst) = header.get_mut(range) {
        dst.copy_from_slice(bytes);
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::format;

    use super::*;

    fn sample_header() -> Gpt {
        Gpt {
            entries_lba: Lba::new(2),
            first_usable_lba: Lba::new(34),
            last_usable_lba: Lba::new(16_318),
            disk_guid: [0xCD; 16],
            entries_count: 128,
            entries_size: 128,
        }
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn encode_then_parse_round_trips() {
        // ARRANGE
        let header = sample_header();

        // ACT
        let sector = header
            .encode(false, 0x4000, 512, 0xDEAD_BEEF)
            .expect("header must encode");
        let (decoded, entries_crc) = Gpt::parse(&sector).expect("header must parse");

        // ASSERT
        assert_eq!(decoded.entries_lba, header.entries_lba);
        assert_eq!(decoded.first_usable_lba, header.first_usable_lba);
        assert_eq!(decoded.last_usable_lba, header.last_usable_lba);
        assert_eq!(decoded.disk_guid, header.disk_guid);
        assert_eq!(decoded.entries_count, header.entries_count);
        assert_eq!(decoded.entries_size, header.entries_size);
        assert_eq!(entries_crc, 0xDEAD_BEEF);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn parse_rejects_corrupted_header_crc() {
        // ARRANGE
        let header = sample_header();
        let mut sector = header
            .encode(false, 0x4000, 512, 0xDEAD_BEEF)
            .expect("header must encode");

        // ACT
        if let Some(byte) = sector.get_mut(40) {
            *byte ^= 1;
        }
        let result = Gpt::parse(&sector);

        // ASSERT
        assert!(matches!(result, Err(GptError::HeaderCrc { .. })));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn parse_rejects_invalid_signature() {
        // ARRANGE
        let header = sample_header();
        let mut sector = header
            .encode(false, 0x4000, 512, 0xDEAD_BEEF)
            .expect("header must encode");
        sector[0] = b'X';

        // ACT
        let result = Gpt::parse(&sector);

        // ASSERT
        assert!(matches!(result, Err(GptError::InvalidSignature)));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn parse_rejects_low_revision() {
        // ARRANGE
        let header = sample_header();
        let mut sector = header
            .encode(false, 0x4000, 512, 0xDEAD_BEEF)
            .expect("header must encode");

        // ACT
        if let Some(revision) = sector.get_mut(8..12) {
            revision.copy_from_slice(&0x0000_0001_u32.to_le_bytes());
        }
        let result = Gpt::parse(&sector);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::UnsupportedRevision(0x0000_0001))
        ));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn parse_rejects_small_header_size() {
        // ARRANGE
        let header = sample_header();
        let mut sector = header
            .encode(false, 0x4000, 512, 0xDEAD_BEEF)
            .expect("header must encode");

        // ACT
        if let Some(size) = sector.get_mut(12..16) {
            size.copy_from_slice(&64_u32.to_le_bytes());
        }
        let result = Gpt::parse(&sector);

        // ASSERT
        assert!(matches!(result, Err(GptError::HeaderTooSmall(64))));
    }

    #[test]
    fn header_debug_output_is_readable() {
        // ARRANGE
        let header = sample_header();

        // ACT
        let debug = format!("{header:?}");

        // ASSERT
        assert!(debug.contains("Gpt"));
    }

    #[test]
    fn backup_encode_places_header_at_end_of_disk() {
        // ARRANGE
        let header = sample_header();
        let sector_count = 0x4000;

        // ACT
        let sector = header
            .encode(true, sector_count, 512, 0xDEAD_BEEF)
            .expect("header must encode");

        // ASSERT
        let current = u64::from_le_bytes(sector[24..32].try_into().expect("slice"));
        let backup = u64::from_le_bytes(sector[32..40].try_into().expect("slice"));
        assert_eq!(
            current,
            sector_count.checked_sub(1).expect("last sector must exist")
        );
        assert_eq!(backup, 1);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn field_rejects_out_of_range() {
        // ARRANGE
        let sector = [0_u8; 512];

        // ACT
        let result = field(&sector, 500..600);

        // ASSERT
        assert!(matches!(result, Err(GptError::HeaderTruncated)));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn le_u32_rejects_truncated_field() {
        // ARRANGE
        let sector = [0_u8; 512];

        // ACT
        let result = le_u32(&sector, 8..10);

        // ASSERT
        assert!(matches!(result, Err(GptError::HeaderTruncated)));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn le_u64_rejects_truncated_field() {
        // ARRANGE
        let sector = [0_u8; 512];

        // ACT
        let result = le_u64(&sector, 8..10);

        // ASSERT
        assert!(matches!(result, Err(GptError::HeaderTruncated)));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn le_u32_rejects_out_of_range() {
        // ARRANGE
        let sector = [0_u8; 512];

        // ACT
        let result = le_u32(&sector, 500..600);

        // ASSERT
        assert!(matches!(result.unwrap_err(), GptError::HeaderTruncated));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn le_u64_rejects_out_of_range() {
        // ARRANGE
        let sector = [0_u8; 512];

        // ACT
        let result = le_u64(&sector, 500..600);

        // ASSERT
        assert!(matches!(result.unwrap_err(), GptError::HeaderTruncated));
    }

    #[test]
    fn encode_rejects_empty_disk() {
        // ARRANGE
        let header = sample_header();

        // ACT
        let result = header.encode(false, 0, 512, 0);

        // ASSERT
        assert!(matches!(result, Err(GptError::DiskTooSmall { sectors: 0 })));
    }

    #[test]
    fn encode_backup_rejects_disk_too_small_for_entries() {
        // ARRANGE
        let header = sample_header();

        // ACT
        let result = header.encode(true, 32, 512, 0);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::DiskTooSmall { sectors: 32 })
        ));
    }

    #[test]
    fn encode_rejects_small_sector_size() {
        // ARRANGE
        let header = sample_header();

        // ACT
        let result = header.encode(false, 2048, 256, 0);

        // ASSERT
        assert!(matches!(result, Err(GptError::SectorSizeTooSmall(256))));
    }
}
