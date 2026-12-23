//! Disk geometry arithmetic shared across the GPT codecs.

use super::super::error::{GptError, Result};
use super::super::units::{Lba, SectorCount};
use super::ENTRIES_BYTES;

/// Shared implementation for [`super::last_usable_lba_for`].
pub(crate) fn last_usable_lba_for(sector_count: SectorCount, sector_size: u64) -> Result<Lba> {
    validate_sector_size(sector_size)?;

    let entries = SectorCount::new(entries_sector_count(sector_size));
    sector_count
        .checked_sub(entries)
        .and_then(|count| count.checked_sub(SectorCount::new(2)))
        .map(|count| Lba::new(count.get()))
        .ok_or(GptError::DiskTooSmall {
            sectors: sector_count.get(),
        })
}

/// Returns the lowest first usable LBA for a disk with this sector size.
///
/// Callers must pass a sector size validated by [`validate_sector_size`].
pub(crate) fn first_usable_lba_for(sector_size: u64) -> Lba {
    let entries = entries_sector_count(sector_size);
    debug_assert!(entries <= 0x4000, "the GPT entries array is bounded");
    match Lba::new(2).checked_add(SectorCount::new(entries)) {
        Some(lba) => lba,
        None => Lba::new(u64::MAX),
    }
}

/// Returns the number of sectors occupied by the GPT partition entry array.
pub(crate) fn entries_sector_count(sector_size: u64) -> u64 {
    let divisor = sector_size.max(1);
    let entries = u64::try_from(ENTRIES_BYTES).unwrap_or(0);

    entries.div_ceil(divisor)
}

/// Returns the size in bytes of the GPT partition entry array region.
pub(crate) fn entries_region_bytes(sector_size: u64) -> Result<u64> {
    validate_sector_size(sector_size)?;
    let sectors = SectorCount::new(entries_sector_count(sector_size));

    sectors
        .checked_mul(sector_size)
        .ok_or(GptError::DiskSizeOverflow)
}

/// Returns the size in bytes of the primary GPT region for the given sector size.
pub(crate) fn primary_gpt_region_size(sector_size: u64) -> Result<u64> {
    validate_sector_size(sector_size)?;
    first_usable_lba_for(sector_size)
        .checked_byte_offset(sector_size)
        .ok_or(GptError::DiskSizeOverflow)
}

/// Returns the byte offset of the backup partition entries array.
pub(crate) fn backup_offset(sector_count: SectorCount, sector_size: u64) -> Result<u64> {
    validate_sector_size(sector_size)?;
    let entries = SectorCount::new(entries_sector_count(sector_size));
    let backup_start = sector_count
        .checked_sub(SectorCount::new(1))
        .and_then(|last| last.checked_sub(entries))
        .ok_or(GptError::DiskTooSmall {
            sectors: sector_count.get(),
        })?;

    backup_start
        .checked_mul(sector_size)
        .ok_or(GptError::DiskSizeOverflow)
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
        let last_usable = last_usable_lba_for(SectorCount::new(sector_count), sector_size)
            .expect("geometry must hold a GPT");

        // ASSERT
        assert_eq!(entries_sector_count(sector_size), 32);
        assert_eq!(last_usable.get(), 2014);
    }

    #[test]
    fn last_usable_lba_for_accounts_for_4k_sector_entries() {
        // ARRANGE
        let sector_count = 2048;
        let sector_size = 4096;

        // ACT
        let last_usable = last_usable_lba_for(SectorCount::new(sector_count), sector_size)
            .expect("geometry must hold a GPT");

        // ASSERT
        assert_eq!(entries_sector_count(sector_size), 4);
        assert_eq!(last_usable.get(), 2048 - 6);
    }

    #[test]
    fn last_usable_lba_for_rejects_sector_size_below_512() {
        // ARRANGE
        let sector_count = 2048;

        // ACT
        let zero = last_usable_lba_for(SectorCount::new(sector_count), 0);
        let small = last_usable_lba_for(SectorCount::new(sector_count), 256);

        // ASSERT
        assert!(matches!(zero, Err(GptError::SectorSizeTooSmall(0))));
        assert!(matches!(small, Err(GptError::SectorSizeTooSmall(256))));
    }

    #[test]
    fn last_usable_lba_for_rejects_disk_too_small() {
        // ARRANGE
        let sector_count = 10;

        // ACT
        let result = last_usable_lba_for(SectorCount::new(sector_count), 512);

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
        let last_usable = last_usable_lba_for(SectorCount::new(sector_count), sector_size)
            .expect("geometry must hold a GPT");

        // ASSERT
        assert_eq!(last_usable.get(), table.last_usable_lba());
    }

    #[test]
    fn first_usable_lba_for_skips_mbr_and_entry_sectors() {
        // ARRANGE
        let sector_size = 512;

        // ACT
        let first_usable = first_usable_lba_for(sector_size);

        // ASSERT
        assert_eq!(entries_sector_count(sector_size), 32);
        assert_eq!(first_usable.get(), 34);
    }

    #[test]
    fn first_usable_lba_for_accounts_for_4k_sector_entries() {
        // ARRANGE
        let sector_size = 4096;

        // ACT
        let first_usable = first_usable_lba_for(sector_size);

        // ASSERT
        assert_eq!(entries_sector_count(sector_size), 4);
        assert_eq!(first_usable.get(), 6);
    }

    #[test]
    fn primary_gpt_region_size_covers_protective_mbr_header_and_entries() {
        // ARRANGE
        let sector_size = 512;

        // ACT
        let size = primary_gpt_region_size(sector_size).expect("region size must fit");

        // ASSERT
        assert_eq!(size, 34 * 512);
    }

    #[test]
    fn primary_gpt_region_size_rejects_byte_overflow() {
        // ARRANGE
        let sector_size = u64::MAX;

        // ACT
        let result = primary_gpt_region_size(sector_size);

        // ASSERT
        assert!(matches!(result, Err(GptError::DiskSizeOverflow)));
    }

    #[test]
    fn backup_offset_rejects_disk_too_small_for_entries() {
        // ARRANGE
        let sector_count = SectorCount::new(32);

        // ACT
        let result = backup_offset(sector_count, 512);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::DiskTooSmall { sectors: 32 })
        ));
    }

    #[test]
    fn backup_offset_rejects_byte_overflow() {
        // ARRANGE
        let sector_count = SectorCount::new(u64::MAX);

        // ACT
        let result = backup_offset(sector_count, 4096);

        // ASSERT
        assert!(matches!(result, Err(GptError::DiskSizeOverflow)));
    }
}
