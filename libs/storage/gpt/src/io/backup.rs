//! Backup GPT recovery for forward-only readers.

use alloc::io::Read;

use super::super::error::{GptError, Result};
use super::super::header::GptHeader;
use super::super::table::geometry::{
    entries_region_bytes, entries_sector_count, first_usable_lba_for, validate_sector_size,
};
use super::super::table::{ENTRIES_BYTES, Table};
use super::{skip, validate_entries_geometry};

/// Reads the backup GPT, see [`super::read_backup`] for the contract.
pub(crate) fn read<'a, R: Read>(
    reader: &mut R,
    sector_count: u64,
    sector_size: u64,
    entries: &'a mut [u8; ENTRIES_BYTES],
) -> Result<Table<'a>> {
    validate_sector_size(sector_size)?;

    reader.read_exact(entries)?;
    let entries_bytes = u64::try_from(ENTRIES_BYTES).unwrap_or(0);
    skip(
        reader,
        entries_region_bytes(sector_size).saturating_sub(entries_bytes),
    )?;

    let mut buffer = [0_u8; 512];
    reader.read_exact(&mut buffer)?;
    let (header, entries_crc) = GptHeader::parse(&buffer)?;
    validate_geometry(&header, sector_count, sector_size)?;

    let computed_crc = crc32fast::hash(entries);
    if entries_crc != computed_crc {
        return Err(GptError::EntriesCrc {
            expected: computed_crc,
            actual: entries_crc,
        });
    }

    Table::from_entries(
        entries,
        header.first_usable_lba,
        header.last_usable_lba,
        sector_size,
        header.disk_guid,
    )
}

fn validate_geometry(header: &GptHeader, sector_count: u64, sector_size: u64) -> Result<()> {
    validate_entries_geometry(header)?;

    let expected_entries_lba = sector_count
        .saturating_sub(1)
        .saturating_sub(entries_sector_count(sector_size));
    if header.entries_lba != expected_entries_lba {
        return Err(GptError::BackupEntriesLba {
            expected: expected_entries_lba,
            actual: header.entries_lba,
        });
    }

    let minimum_first_usable = first_usable_lba_for(sector_size);
    if header.first_usable_lba < minimum_first_usable {
        return Err(GptError::FirstUsableOverlapsEntries {
            first: header.first_usable_lba,
            minimum: minimum_first_usable,
        });
    }

    if header.last_usable_lba >= header.entries_lba {
        return Err(GptError::LastUsableExceedsDisk {
            last: header.last_usable_lba,
            maximum: header.entries_lba.saturating_sub(1),
        });
    }

    Ok(())
}
