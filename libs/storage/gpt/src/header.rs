//! GPT header wire format: parsing and encoding with CRC validation.

use mbr::units::{Lba, SectorCount};

use super::error::{GptError, Result};
use super::table::geometry::validate_sector_size;

/// Size of the GPT header in bytes (the CRC-protected region).
pub(crate) const GPT_SIZE: usize = 92;

// GPT header field offsets within the 92-byte header.
const HDR_SIGNATURE: usize = 0;
const HDR_REVISION: usize = 8;
const HDR_SIZE: usize = 12;
const HDR_CRC: usize = 16;
const HDR_CURRENT_LBA: usize = 24;
const HDR_BACKUP_LBA: usize = 32;
const HDR_FIRST_USABLE: usize = 40;
const HDR_LAST_USABLE: usize = 48;
const HDR_DISK_GUID: usize = 56;
const HDR_ENTRIES_LBA: usize = 72;
const HDR_ENTRIES_COUNT: usize = 80;
const HDR_ENTRY_SIZE: usize = 84;
const HDR_ENTRIES_CRC: usize = 88;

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
        let signature = byte_access::read::bytes(sector, HDR_SIGNATURE, b"EFI PART".len())
            .map_err(truncated)?;
        if signature != b"EFI PART" {
            return Err(GptError::InvalidSignature);
        }

        let revision = byte_access::read::u32_le(sector, HDR_REVISION).map_err(truncated)?;
        if revision < 0x0001_0000 {
            return Err(GptError::UnsupportedRevision(revision));
        }

        let header_size = byte_access::read::u32_le(sector, HDR_SIZE).map_err(truncated)?;
        if header_size < u32::try_from(GPT_SIZE).unwrap_or(0) {
            return Err(GptError::HeaderTooSmall(header_size));
        }

        let header_crc = byte_access::read::u32_le(sector, HDR_CRC).map_err(truncated)?;
        let mut crc_buffer = byte_access::read::array::<GPT_SIZE>(sector, 0).map_err(truncated)?;
        byte_access::write::u32_le(&mut crc_buffer, HDR_CRC, 0).map_err(truncated)?;
        let computed_crc = crc32fast::hash(&crc_buffer);
        if computed_crc != header_crc {
            return Err(GptError::HeaderCrc {
                expected: computed_crc,
                actual: header_crc,
            });
        }

        let header = Self {
            entries_lba: Lba::new(
                byte_access::read::u64_le(sector, HDR_ENTRIES_LBA).map_err(truncated)?,
            ),
            first_usable_lba: Lba::new(
                byte_access::read::u64_le(sector, HDR_FIRST_USABLE).map_err(truncated)?,
            ),
            last_usable_lba: Lba::new(
                byte_access::read::u64_le(sector, HDR_LAST_USABLE).map_err(truncated)?,
            ),
            disk_guid: byte_access::read::array::<16>(sector, HDR_DISK_GUID).map_err(truncated)?,
            entries_count: byte_access::read::u32_le(sector, HDR_ENTRIES_COUNT)
                .map_err(truncated)?,
            entries_size: byte_access::read::u32_le(sector, HDR_ENTRY_SIZE).map_err(truncated)?,
        };

        Ok((
            header,
            byte_access::read::u32_le(sector, HDR_ENTRIES_CRC).map_err(truncated)?,
        ))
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
        byte_access::write::bytes(&mut header, HDR_SIGNATURE, b"EFI PART").map_err(truncated)?;
        byte_access::write::u32_le(&mut header, HDR_REVISION, 0x0001_0000).map_err(truncated)?;
        byte_access::write::u32_le(&mut header, HDR_SIZE, u32::try_from(GPT_SIZE).unwrap_or(0))
            .map_err(truncated)?;

        let (current_lba, backup_lba) = if backup {
            (last_lba, Lba::new(1))
        } else {
            (Lba::new(1), last_lba)
        };
        byte_access::write::u64_le(&mut header, HDR_CURRENT_LBA, current_lba.get())
            .map_err(truncated)?;
        byte_access::write::u64_le(&mut header, HDR_BACKUP_LBA, backup_lba.get())
            .map_err(truncated)?;
        byte_access::write::u64_le(&mut header, HDR_FIRST_USABLE, self.first_usable_lba.get())
            .map_err(truncated)?;
        byte_access::write::u64_le(&mut header, HDR_LAST_USABLE, self.last_usable_lba.get())
            .map_err(truncated)?;
        byte_access::write::bytes(&mut header, HDR_DISK_GUID, &self.disk_guid)
            .map_err(truncated)?;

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
        byte_access::write::u64_le(&mut header, HDR_ENTRIES_LBA, entries_lba.get())
            .map_err(truncated)?;
        byte_access::write::u32_le(&mut header, HDR_ENTRIES_COUNT, self.entries_count)
            .map_err(truncated)?;
        byte_access::write::u32_le(&mut header, HDR_ENTRY_SIZE, self.entries_size)
            .map_err(truncated)?;
        byte_access::write::u32_le(&mut header, HDR_ENTRIES_CRC, entries_crc).map_err(truncated)?;

        let header_crc = crc32fast::hash(&header);
        byte_access::write::u32_le(&mut header, HDR_CRC, header_crc).map_err(truncated)?;

        let mut sector = [0_u8; 512];
        byte_access::write::bytes(&mut sector, 0, &header).map_err(truncated)?;

        Ok(sector)
    }
}

const fn truncated(_error: byte_access::error::ByteAccessError) -> GptError {
    GptError::HeaderTruncated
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

    #[test]
    fn truncated_maps_byte_access_errors_to_header_truncated() {
        // ARRANGE
        let errors = [
            byte_access::error::ByteAccessError::Truncated {
                available: 0,
                required: 8,
            },
            byte_access::error::ByteAccessError::TooSmall {
                capacity: 0,
                required: 8,
            },
            byte_access::error::ByteAccessError::Overflow,
        ];

        // ACT
        let mapped = errors.map(truncated);

        // ASSERT
        for error in mapped {
            assert!(matches!(error, GptError::HeaderTruncated));
        }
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
