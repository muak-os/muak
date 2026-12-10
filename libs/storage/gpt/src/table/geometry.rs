//! Disk geometry arithmetic shared across the GPT codecs.

use super::super::error::{GptError, Result};
use super::{ENTRIES_COUNT, ENTRY_SIZE};

/// Shared implementation for [`super::last_usable_lba_for`].
pub(crate) fn last_usable_lba_for(sector_count: u64, sector_size: u64) -> Result<u64> {
    validate_sector_size(sector_size)?;

    sector_count
        .checked_sub(entries_sector_count(sector_size))
        .and_then(|count| count.checked_sub(2))
        .ok_or(GptError::DiskTooSmall {
            sectors: sector_count,
        })
}

/// Returns the lowest first usable LBA for a disk with this sector size.
///
/// Callers must pass a sector size validated by [`validate_sector_size`].
pub(crate) fn first_usable_lba_for(sector_size: u64) -> u64 {
    2_u64.saturating_add(entries_sector_count(sector_size))
}

/// Returns the number of sectors occupied by the GPT partition entry array.
pub(crate) fn entries_sector_count(sector_size: u64) -> u64 {
    let divisor = sector_size.max(1);

    u64::from(ENTRY_SIZE)
        .saturating_mul(u64::try_from(ENTRIES_COUNT).unwrap_or(0))
        .div_ceil(divisor)
}

/// Returns the size in bytes of the GPT partition entry array region.
pub(crate) fn entries_region_bytes(sector_size: u64) -> u64 {
    entries_sector_count(sector_size).saturating_mul(sector_size)
}

/// Returns the size in bytes of the primary GPT region for the given sector size.
pub(crate) fn primary_gpt_region_size(sector_size: u64) -> u64 {
    first_usable_lba_for(sector_size).saturating_mul(sector_size)
}

/// Returns the byte offset of the backup partition entries array.
pub(crate) fn backup_offset(sector_count: u64, sector_size: u64) -> u64 {
    sector_count
        .saturating_sub(1)
        .saturating_sub(entries_sector_count(sector_size))
        .saturating_mul(sector_size)
}

/// Returns an error when `sector_size` cannot hold the 512-byte GPT structures.
pub(crate) const fn validate_sector_size(sector_size: u64) -> Result<()> {
    if sector_size < 512 {
        return Err(GptError::SectorSizeTooSmall(sector_size));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{ENTRIES_BYTES, Table};
    use super::*;

    #[test]
    fn last_usable_lba_for_clears_entries_and_backup() {
        // ARRANGE
        let sector_count = 2048;
        let sector_size = 512;

        // ACT
        let last_usable =
            last_usable_lba_for(sector_count, sector_size).expect("geometry must hold a GPT");

        // ASSERT
        assert_eq!(entries_sector_count(sector_size), 32);
        assert_eq!(last_usable, 2014);
    }

    #[test]
    fn last_usable_lba_for_accounts_for_4k_sector_entries() {
        // ARRANGE
        let sector_count = 2048;
        let sector_size = 4096;

        // ACT
        let last_usable =
            last_usable_lba_for(sector_count, sector_size).expect("geometry must hold a GPT");

        // ASSERT
        assert_eq!(entries_sector_count(sector_size), 4);
        assert_eq!(last_usable, 2048 - 6);
    }

    #[test]
    fn last_usable_lba_for_rejects_sector_size_below_512() {
        // ARRANGE
        let sector_count = 2048;

        // ACT
        let zero = last_usable_lba_for(sector_count, 0);
        let small = last_usable_lba_for(sector_count, 256);

        // ASSERT
        assert!(matches!(zero, Err(GptError::SectorSizeTooSmall(0))));
        assert!(matches!(small, Err(GptError::SectorSizeTooSmall(256))));
    }

    #[test]
    fn last_usable_lba_for_rejects_disk_too_small() {
        // ARRANGE
        let sector_count = 10;

        // ACT
        let result = last_usable_lba_for(sector_count, 512);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::DiskTooSmall { sectors: 10 })
        ));
    }

    #[test]
    fn last_usable_lba_for_agrees_with_created_table() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let sector_size = 512;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let table = Table::create(&mut entries, sector_count, sector_size, [0xCD; 16])
            .expect("table must be created");

        // ACT
        let last_usable =
            last_usable_lba_for(sector_count, sector_size).expect("geometry must hold a GPT");

        // ASSERT
        assert_eq!(last_usable, table.last_usable_lba());
    }

    #[test]
    fn first_usable_lba_for_skips_mbr_and_entry_sectors() {
        // ARRANGE
        let sector_size = 512;

        // ACT
        let first_usable = first_usable_lba_for(sector_size);

        // ASSERT
        assert_eq!(entries_sector_count(sector_size), 32);
        assert_eq!(first_usable, 34);
    }

    #[test]
    fn first_usable_lba_for_accounts_for_4k_sector_entries() {
        // ARRANGE
        let sector_size = 4096;

        // ACT
        let first_usable = first_usable_lba_for(sector_size);

        // ASSERT
        assert_eq!(entries_sector_count(sector_size), 4);
        assert_eq!(first_usable, 6);
    }

    #[test]
    fn primary_gpt_region_size_covers_protective_mbr_header_and_entries() {
        // ARRANGE
        let sector_size = 512;

        // ACT
        let size = primary_gpt_region_size(sector_size);

        // ASSERT
        assert_eq!(size, 34 * 512);
    }
}
