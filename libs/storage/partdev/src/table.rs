//! Reading and writing the GPT that lives on a device.

use std::fs::File;

use blockdev::io;
use gpt::error::GptError;
use gpt::table::{ENTRIES_BYTES, Table};

use crate::error::{PartdevError, Result};
use crate::kernel::Kernel;

/// Reads the GPT from `file`, falling back to the backup copy, without moving its cursor.
///
/// # Errors
///
/// Returns an error when both copies are unusable, reporting the most informative
/// of the two failures.
pub fn read<'a>(file: &File, entries: &'a mut [u8; ENTRIES_BYTES]) -> Result<Table<'a>> {
    let mut positioned = io::Positioned::at(file, 0);
    let mut error = match gpt::io::read(&mut positioned, &mut *entries) {
        Ok(table) => return Ok(table),
        Err(error) => error,
    };

    let Ok(size) = device_size(file) else {
        return Err(error.into());
    };

    for sector_size in [512_u64, 4096] {
        let sector_count = size.checked_div(sector_size).unwrap_or(0);
        if gpt::table::last_usable_lba_for(sector_count, sector_size).is_err() {
            continue;
        }
        let Ok(offset) = gpt::table::backup_offset(sector_count, sector_size) else {
            continue;
        };
        let mut positioned = io::Positioned::at(file, offset);
        match gpt::io::read_backup(&mut positioned, sector_count, sector_size, &mut *entries) {
            Ok(table) => return Ok(table),
            Err(candidate) if rank(&candidate) > rank(&error) => error = candidate,
            Err(_) => {}
        }
    }

    Err(error.into())
}

const fn rank(error: &GptError) -> u8 {
    match *error {
        GptError::InvalidSignature => 0,
        GptError::BackupEntriesLba { .. } | GptError::Io(_) => 1,
        GptError::UnsupportedRevision(_)
        | GptError::HeaderTooSmall(_)
        | GptError::HeaderCrc { .. }
        | GptError::HeaderTruncated
        | GptError::EntriesLbaOverflow
        | GptError::UnsupportedEntryCount(_)
        | GptError::UnsupportedEntrySize(_)
        | GptError::PrimaryEntriesNotAtLba2(_)
        | GptError::UsableRangeInverted { .. }
        | GptError::FirstUsableOverlapsEntries { .. }
        | GptError::EntriesCrc { .. }
        | GptError::StreamEnded
        | GptError::DiskSizeOverflow
        | GptError::SectorSizeTooSmall(_)
        | GptError::DiskTooSmall { .. }
        | GptError::LastUsableExceedsDisk { .. }
        | GptError::InvalidPartitionNumber(_)
        | GptError::PartitionNumberOutOfRange(_)
        | GptError::PartitionSlotEmpty(_)
        | GptError::NameTooLong { .. }
        | GptError::NameContainsNul
        | GptError::Placement(_)
        | GptError::Mbr(_) => 2,
    }
}

/// Writes the primary and backup GPT to `file`, then flushes it to disk.
///
/// # Errors
///
/// Returns an error when `device_size` is smaller than one sector, when writing
/// fails, or when the device cannot be synced.
pub fn commit(file: &File, table: &Table<'_>, device_size: u64) -> Result<()> {
    let sector_count = device_size.checked_div(table.sector_size()).unwrap_or(0);
    if sector_count == 0 {
        return Err(PartdevError::DeviceTooSmall);
    }

    gpt::io::write_primary(table, sector_count, &mut io::Positioned::at(file, 0))?;
    let backup_offset = table.backup_data_offset(sector_count)?;
    gpt::io::write_backup(
        table,
        sector_count,
        &mut io::Positioned::at(file, backup_offset),
    )?;
    io::sync(file)?;

    Ok(())
}

/// Returns the size in bytes of the device behind `file`.
///
/// # Errors
///
/// Returns an error when the device size cannot be read.
pub fn device_size(file: &File) -> Result<u64> {
    device_size_in(&crate::handle(), file)
}

/// Returns the size in bytes of the device behind `file`, as reported by `kernel`.
///
/// # Errors
///
/// Returns an error when the device size cannot be read.
pub fn device_size_in<K: Kernel>(kernel: &K, file: &File) -> Result<u64> {
    kernel.size(file)
}
