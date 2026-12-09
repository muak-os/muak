//! Reading and writing the GPT that lives on a device.
//!
//! Every byte count crossing this boundary is expressed in bytes. The number of
//! sectors is only derived here, from the sector size of the table itself,
//! because the GPT codecs interpret a sector count in the units of the table.

use std::fs::File;

use blockdev::io;
use parttable::gpt;
use parttable::gpt::table::{ENTRIES_BYTES, Table};

use crate::error::{PartdevError, Result};
use crate::kernel::Kernel;

/// Reads the primary GPT from `file` without moving its cursor.
/// On error the contents of `entries` are unspecified.
///
/// # Errors
///
/// Returns an error when the stream is truncated or the header or entries are corrupt.
pub fn read<'a>(file: &File, entries: &'a mut [u8; ENTRIES_BYTES]) -> Result<Table<'a>> {
    let mut positioned = io::Positioned::at(file, 0);

    Ok(gpt::io::read(&mut positioned, entries)?)
}

/// Writes the primary and backup GPT to `file`, then flushes it to disk.
///
/// `device_size` is the size of the device in bytes; it is converted to the
/// sector units of `table` before the backup GPT is placed.
///
/// # Errors
///
/// Returns an error when `device_size` is smaller than one sector, when writing
/// fails, or when the device cannot be synced.
pub fn commit(file: &File, table: &Table<'_>, device_size: u64) -> Result<()> {
    let sector_count = device_size.checked_div(table.sector_size()).unwrap_or(0);
    if sector_count == 0 {
        return Err(PartdevError::UnknownDeviceSize);
    }

    gpt::io::write_primary(table, sector_count, &mut io::Positioned::at(file, 0))?;
    gpt::io::write_backup(
        table,
        sector_count,
        &mut io::Positioned::at(file, table.backup_data_offset(sector_count)),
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
