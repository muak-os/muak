//! GPT protective MBR construction.

use mbr::units::{Lba, SectorCount};
use mbr::{self, BYTES, PartitionEntry};

use super::error::Result;

/// The MBR partition type marking a protective GPT entry.
pub const MBR_TYPE: u8 = 0xEE;

/// Returns the protective MBR partition size in LBAs.
///
/// Sizes above the 32-bit MBR field clamp to `u32::MAX` and disks smaller than
/// one sector clamp to zero, matching the protective MBR convention.
#[must_use = "callers need the size to cover the whole disk"]
pub fn size_lba(disk_size: u64, sector_size: u64) -> u32 {
    let Some(sectors) = disk_size.checked_div(sector_size) else {
        return 0;
    };

    u32::try_from(sectors.saturating_sub(1).min(u64::from(u32::MAX))).unwrap_or(u32::MAX)
}

/// Returns a complete 512-byte protective MBR as a fixed-size array.
///
/// # Errors
///
/// Returns an error when the protective entry does not fit the MBR fields.
#[must_use = "callers need the sector bytes to write the protective MBR"]
pub fn bytes(disk_size: u64, sector_size: u64) -> Result<[u8; BYTES]> {
    let entry = PartitionEntry {
        bootable: false,
        partition_type: MBR_TYPE,
        starting_lba: Lba::new(1),
        size_lba: SectorCount::new(u64::from(size_lba(disk_size, sector_size))),
    };

    Ok(mbr::bytes(&entry)?)
}

#[cfg(test)]
mod tests {
    use mbr::PARTITION_ENTRY_OFFSET;

    use super::*;

    #[test]
    fn size_lba_uses_all_remaining_sectors() {
        // ARRANGE
        let disk_size = 4096;

        // ACT
        let size = size_lba(disk_size, 512);

        // ASSERT
        assert_eq!(size, 7);
    }

    #[test]
    fn size_lba_clamps_large_disks() {
        // ARRANGE
        let disk_size = (u64::from(u32::MAX) + 100) * 512;

        // ACT
        let size = size_lba(disk_size, 512);

        // ASSERT
        assert_eq!(size, u32::MAX);
    }

    #[test]
    fn size_lba_handles_empty_disk() {
        // ARRANGE
        let disk_size = 0;

        // ACT
        let size = size_lba(disk_size, 512);

        // ASSERT
        assert_eq!(size, 0);
    }

    #[test]
    fn size_lba_handles_zero_sector_size() {
        // ARRANGE
        let disk_size = 4096;

        // ACT
        let size = size_lba(disk_size, 0);

        // ASSERT
        assert_eq!(size, 0);
    }

    #[test]
    fn protective_type_is_the_efi_gpt_marker() {
        // ARRANGE
        let expected = 0xEE;

        // ACT
        let actual = MBR_TYPE;

        // ASSERT
        assert_eq!(actual, expected);
    }

    #[test]
    fn bytes_embeds_protective_type_and_signature() {
        // ARRANGE
        let disk_size = 4096;

        // ACT
        let mbr = bytes(disk_size, 512).expect("protective MBR must encode");

        // ASSERT
        assert_eq!(mbr.get(PARTITION_ENTRY_OFFSET + 4), Some(&MBR_TYPE));
        assert_eq!(
            mbr.get(PARTITION_ENTRY_OFFSET + 8..PARTITION_ENTRY_OFFSET + 12),
            Some(&1_u32.to_le_bytes()[..])
        );
        assert_eq!(mbr.get(BYTES - 2), Some(&0x55));
        assert_eq!(mbr.get(BYTES - 1), Some(&0xAA));
    }
}
