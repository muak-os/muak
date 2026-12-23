//! GPT streaming I/O.

#[cfg(feature = "alloc")]
mod backup;

#[cfg(feature = "alloc")]
use alloc::io::Read;
use core::io::Write;

use super::error::{GptError, Result};
#[cfg(feature = "alloc")]
use super::header::Gpt;
use super::protective;
use super::table::geometry::entries_region_bytes;
#[cfg(feature = "alloc")]
use super::table::geometry::first_usable_lba_for;
use super::table::{ENTRIES_BYTES, Table};
#[cfg(feature = "alloc")]
use super::table::{ENTRIES_COUNT, ENTRY_SIZE};
#[cfg(feature = "alloc")]
use super::units::Lba;

// Bytes of zero padding written in one chunk.
const PAD_CHUNK_BYTES: usize = 4096;

/// Reads a GPT table from a forward-only reader into `entries`.
///
/// Only the primary GPT copy is read; use [`read_backup`] to recover a table
/// from an intact backup copy.
/// The sector size is probed (512 then 4096 bytes) like the GPT spec allows.
/// On error the contents of `entries` are unspecified.
///
/// # Errors
///
/// Returns an error when the stream is truncated, the header or entries are
/// corrupt, or the entries geometry is unsupported.
#[cfg(feature = "alloc")]
pub fn read<'a, R: Read>(
    reader: &mut R,
    entries: &'a mut [u8; ENTRIES_BYTES],
) -> Result<Table<'a>> {
    let mut buffer = [0_u8; 512];
    reader.read_exact(&mut buffer)?;
    let mut position = 512_u64;

    let mut sector_size = 512_u64;
    reader.read_exact(&mut buffer)?;
    position = position
        .checked_add(512)
        .ok_or(GptError::EntriesLbaOverflow)?;
    if !buffer.starts_with(b"EFI PART") {
        let remaining = 4096_u64
            .checked_sub(position)
            .ok_or(GptError::EntriesLbaOverflow)?;
        skip(reader, remaining)?;
        position = 4096;
        reader.read_exact(&mut buffer)?;
        position = position
            .checked_add(512)
            .ok_or(GptError::EntriesLbaOverflow)?;
        sector_size = 4096;
    }

    let (header, entries_crc) = Gpt::parse(&buffer)?;
    validate_geometry(&header, sector_size)?;

    let entries_offset = header
        .entries_lba
        .get()
        .checked_mul(sector_size)
        .ok_or(GptError::EntriesLbaOverflow)?;
    if entries_offset > position {
        let gap = entries_offset
            .checked_sub(position)
            .ok_or(GptError::EntriesLbaOverflow)?;
        skip(reader, gap)?;
    }

    reader.read_exact(entries)?;
    let computed_crc = crc32fast::hash(entries);
    if entries_crc != computed_crc {
        return Err(GptError::EntriesCrc {
            expected: computed_crc,
            actual: entries_crc,
        });
    }

    Table::from_entries(
        entries,
        header.first_usable_lba.get(),
        header.last_usable_lba.get(),
        sector_size,
        header.disk_guid,
    )
}

/// Reads the backup GPT from a forward-only reader positioned at the backup entries.
///
/// The backup copy stores the partition entries first, then the header in the
/// disk's last LBA. `sector_count` must be the same `device_size / sector_size`
/// used to compute the offset, and the caller must position `reader` at
/// [`super::table::backup_offset`]`(sector_count, sector_size)`; the reader must
/// not rewind.
///
/// # Errors
///
/// Returns an error when the stream is truncated, the entries geometry does not
/// match the disk, or the header or entries are corrupt.
#[cfg(feature = "alloc")]
pub fn read_backup<'a, R: Read>(
    reader: &mut R,
    sector_count: u64,
    sector_size: u64,
    entries: &'a mut [u8; ENTRIES_BYTES],
) -> Result<Table<'a>> {
    backup::read(reader, sector_count, sector_size, entries)
}

/// Writes the protective MBR, GPT header, and partition entries sequentially.
///
/// Every region is padded to whole sectors of the table, so the bytes written
/// always total [`Table::primary_gpt_size`].
///
/// # Errors
///
/// Returns an error when writing the data fails, when the table's sector size is
/// smaller than 512 bytes, or when the table does not fit the disk.
pub fn write_primary<W: Write>(table: &Table<'_>, sector_count: u64, writer: &mut W) -> Result<()> {
    let sector_size = table.sector_size();
    let disk_size = sector_count
        .checked_mul(sector_size)
        .ok_or(GptError::DiskSizeOverflow)?;
    let mbr = protective::bytes(disk_size, sector_size)?;
    writer.write_all(&mbr)?;
    let mbr_padding = sector_size
        .checked_sub(as_u64(mbr.len()))
        .ok_or(GptError::SectorSizeTooSmall(sector_size))?;
    write_padding(writer, mbr_padding)?;

    write_region(table, sector_count, false, writer)
}

/// Writes the backup GPT (partition entries + header) sequentially.
///
/// Both regions are padded to whole sectors of the table, so the bytes written
/// always total `(entries_sector_count + 1) * sector_size` and end exactly at the
/// last sector boundary of the disk.
///
/// # Errors
///
/// Returns an error when writing the data fails, when the table's sector size is
/// smaller than 512 bytes, or when the table does not fit the disk.
pub fn write_backup<W: Write>(table: &Table<'_>, sector_count: u64, writer: &mut W) -> Result<()> {
    write_region(table, sector_count, true, writer)
}

fn write_region<W: Write>(
    table: &Table<'_>,
    sector_count: u64,
    backup: bool,
    writer: &mut W,
) -> Result<()> {
    table.validate_disk_size(sector_count)?;

    let sector_size = table.sector_size();
    let entries_padding = entries_region_bytes(sector_size)?
        .checked_sub(as_u64(ENTRIES_BYTES))
        .ok_or(GptError::DiskSizeOverflow)?;
    let header =
        table
            .to_header()
            .encode(backup, sector_count, sector_size, table.entries_crc())?;
    let header_padding = sector_size
        .checked_sub(as_u64(header.len()))
        .ok_or(GptError::SectorSizeTooSmall(sector_size))?;
    if backup {
        writer.write_all(table.entries())?;
        write_padding(writer, entries_padding)?;
        writer.write_all(&header)?;
        write_padding(writer, header_padding)?;
    } else {
        writer.write_all(&header)?;
        write_padding(writer, header_padding)?;
        writer.write_all(table.entries())?;
        write_padding(writer, entries_padding)?;
    }

    Ok(())
}

fn as_u64(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

fn write_padding<W: Write>(writer: &mut W, mut remaining: u64) -> Result<()> {
    let padding = [0_u8; PAD_CHUNK_BYTES];

    while remaining > 0 {
        let chunk = usize::try_from(remaining.min(as_u64(PAD_CHUNK_BYTES)))
            .map_err(|_conversion_error| GptError::DiskSizeOverflow)?;
        writer.write_all(padding.get(..chunk).unwrap_or(&[]))?;
        let step = u64::try_from(chunk).map_err(|_conversion_error| GptError::DiskSizeOverflow)?;
        remaining = remaining
            .checked_sub(step)
            .ok_or(GptError::DiskSizeOverflow)?;
    }

    Ok(())
}

#[cfg(feature = "alloc")]
fn validate_geometry(header: &Gpt, sector_size: u64) -> Result<()> {
    validate_entries_geometry(header)?;

    if header.entries_lba != Lba::new(2) {
        return Err(GptError::PrimaryEntriesNotAtLba2(header.entries_lba.get()));
    }

    let minimum_first_usable = first_usable_lba_for(sector_size);
    if header.first_usable_lba < minimum_first_usable {
        return Err(GptError::FirstUsableOverlapsEntries {
            first: header.first_usable_lba.get(),
            minimum: minimum_first_usable.get(),
        });
    }

    Ok(())
}

#[cfg(feature = "alloc")]
fn validate_entries_geometry(header: &Gpt) -> Result<()> {
    if header.entries_count != u32::try_from(ENTRIES_COUNT).unwrap_or(0) {
        return Err(GptError::UnsupportedEntryCount(header.entries_count));
    }
    if header.entries_size != ENTRY_SIZE {
        return Err(GptError::UnsupportedEntrySize(header.entries_size));
    }
    if header.first_usable_lba > header.last_usable_lba {
        return Err(GptError::UsableRangeInverted {
            first: header.first_usable_lba.get(),
            last: header.last_usable_lba.get(),
        });
    }

    Ok(())
}

#[cfg(feature = "alloc")]
fn skip<R: Read>(reader: &mut R, mut remaining: u64) -> Result<()> {
    let mut scratch = [0_u8; 4096];

    while remaining > 0 {
        let chunk = usize::try_from(remaining.min(4096))
            .map_err(|_conversion_error| GptError::DiskSizeOverflow)?;
        let buffer = scratch.get_mut(..chunk).unwrap_or(&mut []);
        let read = match reader.read(buffer) {
            Ok(read) => read,
            Err(error) if error.kind() == core::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        if read == 0 {
            return Err(GptError::StreamEnded);
        }
        let consumed =
            u64::try_from(read).map_err(|_conversion_error| GptError::DiskSizeOverflow)?;
        remaining = remaining
            .checked_sub(consumed)
            .ok_or(GptError::DiskSizeOverflow)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    #[cfg(feature = "alloc")]
    use alloc::vec;
    use alloc::vec::Vec;

    use esp::EFI_GUID;

    use super::super::name::Name;
    use super::super::partition::{LINUX_FS_GUID, Partition};
    #[cfg(feature = "alloc")]
    use super::super::table::backup_offset;
    use super::super::table::geometry::{entries_sector_count, primary_gpt_region_size};
    use super::*;

    #[cfg(feature = "alloc")]
    struct InterruptOnce<'a> {
        remaining: &'a [u8],
        interrupted: bool,
    }

    #[cfg(feature = "alloc")]
    impl Read for InterruptOnce<'_> {
        fn read(&mut self, buf: &mut [u8]) -> core::io::Result<usize> {
            interrupt_or_fill(&mut self.interrupted, &mut self.remaining, buf)
        }
    }

    #[cfg(feature = "alloc")]
    fn interrupt_or_fill(
        interrupted: &mut bool,
        remaining: &mut &[u8],
        buf: &mut [u8],
    ) -> core::io::Result<usize> {
        if *interrupted {
            return Ok(fill_once(remaining, buf));
        }
        *interrupted = true;

        Err(core::io::Error::from(core::io::ErrorKind::Interrupted))
    }

    #[cfg(feature = "alloc")]
    fn fill_once(remaining: &mut &[u8], buf: &mut [u8]) -> usize {
        let count = remaining.len().min(buf.len());
        let (head, tail) = remaining.split_at(count);
        let (dst, _) = buf.split_at_mut(count);
        dst.copy_from_slice(head);
        *remaining = tail;

        count
    }

    fn name(source: &str) -> Name {
        Name::new(source).expect("valid name")
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn skip_retries_interrupted_reads() {
        // ARRANGE
        let data = [0xAA_u8; 8];
        let mut reader = InterruptOnce {
            remaining: &data,
            interrupted: false,
        };

        // ACT
        let result = skip(&mut reader, 8);

        // ASSERT
        result.expect("skip must retry interrupted reads");
    }

    fn sample_table(entries: &mut [u8; ENTRIES_BYTES]) -> Table<'_> {
        let sector_count = 8 * 2048;
        let mut table =
            Table::create(entries, sector_count, 512, [0xCD; 16]).expect("table must be created");
        table.set_partition(
            1,
            &Partition {
                type_guid: EFI_GUID,
                unique_guid: [0xAB; 16],
                starting_lba: 2048,
                ending_lba: 4095,
                attributes: 0,
                name: name("EFI"),
            },
        );

        table
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn write_then_read_round_trips_primary() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let table = sample_table(&mut table_entries);
        let mut read_entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let mut buf = Vec::new();
        write_primary(&table, sector_count, &mut buf).expect("primary write must succeed");
        let mut reader: &[u8] = &buf;
        let reread = read(&mut reader, &mut read_entries).expect("table must be readable");

        // ASSERT
        let partition = reread.partition(1).expect("partition must exist");
        assert_eq!(partition.type_guid, EFI_GUID);
        assert_eq!(partition.starting_lba, 2048);
        assert_eq!(partition.ending_lba, 4095);
        assert_eq!(partition.name, "EFI");
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_accepts_full_disk_image_with_backup_at_end() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let table = sample_table(&mut table_entries);
        let mut read_entries = [0_u8; ENTRIES_BYTES];
        let mut disk = Vec::new();
        write_primary(&table, sector_count, &mut disk).expect("primary write must succeed");
        let backup_offset = table
            .backup_data_offset(sector_count)
            .expect("backup offset must compute");
        disk.resize(usize::try_from(backup_offset).unwrap_or(0), 0);
        write_backup(&table, sector_count, &mut disk).expect("backup write must succeed");

        // ACT
        let mut reader: &[u8] = &disk;
        let reread = read(&mut reader, &mut read_entries).expect("table must be readable");

        // ASSERT
        assert_eq!(reread.partition(1).expect("partition").name, "EFI");
        assert_eq!(
            disk.len(),
            usize::try_from(sector_count.checked_mul(512).expect("disk bytes must fit"))
                .unwrap_or(0)
        );
    }

    #[test]
    fn primary_and_backup_regions_have_stable_layout() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let table = sample_table(&mut table_entries);
        let mut primary = Vec::new();
        let mut backup = Vec::new();

        // ACT
        write_primary(&table, sector_count, &mut primary).expect("primary write must succeed");
        write_backup(&table, sector_count, &mut backup).expect("backup write must succeed");

        // ASSERT
        assert_eq!(primary.len(), 512 + 512 + ENTRIES_BYTES);
        assert_eq!(primary.len(), 17408);
        assert_eq!(backup.len(), ENTRIES_BYTES + 512);
        assert_eq!(primary.get(512..520), Some(b"EFI PART".as_slice()));
        assert_eq!(
            backup.get(ENTRIES_BYTES..ENTRIES_BYTES + 8),
            Some(b"EFI PART".as_slice())
        );
    }

    #[test]
    fn primary_and_backup_regions_span_whole_4096_byte_sectors() {
        // ARRANGE
        let sector_count = 256;
        let sector_size = 4096;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let mut table = Table::create(&mut table_entries, sector_count, sector_size, [0xCD; 16])
            .expect("table must be created");
        table.set_partition(
            1,
            &Partition {
                type_guid: EFI_GUID,
                unique_guid: [0xAB; 16],
                starting_lba: 6,
                ending_lba: 100,
                attributes: 0,
                name: name("EFI"),
            },
        );
        table.set_partition(
            40,
            &Partition {
                type_guid: LINUX_FS_GUID,
                unique_guid: [0xBC; 16],
                starting_lba: 120,
                ending_lba: 200,
                attributes: 0,
                name: name("STATE"),
            },
        );
        let mut primary = Vec::new();
        let mut backup = Vec::new();

        // ACT
        write_primary(&table, sector_count, &mut primary).expect("primary write must succeed");
        write_backup(&table, sector_count, &mut backup).expect("backup write must succeed");

        // ASSERT
        assert_eq!(
            u64::try_from(primary.len()).unwrap_or(0),
            primary_gpt_region_size(sector_size).expect("region size must compute")
        );
        assert_eq!(primary.len(), 2 * 4096 + ENTRIES_BYTES);
        assert_eq!(primary.get(512..4096), Some([0_u8; 3584].as_slice()));
        assert_eq!(primary.get(4096..4104), Some(b"EFI PART".as_slice()));
        assert_eq!(primary.get(4608..8192), Some([0_u8; 3584].as_slice()));
        assert_eq!(
            primary.get(8192..8192 + ENTRIES_BYTES),
            Some(table.entries().as_slice())
        );
        assert_eq!(
            u64::try_from(backup.len()).unwrap_or(0),
            (entries_sector_count(sector_size) + 1) * 4096
        );
        assert_eq!(backup.len(), 20480);
        assert_eq!(
            backup.get(ENTRIES_BYTES..ENTRIES_BYTES + 8),
            Some(b"EFI PART".as_slice())
        );
        assert_eq!(backup.get(16896..20480), Some([0_u8; 3584].as_slice()));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn write_then_read_round_trips_primary_with_4096_byte_sectors() {
        // ARRANGE
        let sector_count = 256;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let mut table = Table::create(&mut table_entries, sector_count, 4096, [0xCD; 16])
            .expect("table must be created");
        table.set_partition(
            1,
            &Partition {
                type_guid: LINUX_FS_GUID,
                unique_guid: [0xAB; 16],
                starting_lba: 6,
                ending_lba: 100,
                attributes: 0,
                name: name("STATE"),
            },
        );
        let mut read_entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let mut buf = Vec::new();
        write_primary(&table, sector_count, &mut buf).expect("primary write must succeed");
        let mut reader: &[u8] = &buf;
        let reread = read(&mut reader, &mut read_entries).expect("table must be readable");

        // ASSERT
        assert_eq!(reread.sector_size(), 4096);
        let partition = reread.partition(1).expect("partition must exist");
        assert_eq!(partition.type_guid, LINUX_FS_GUID);
        assert_eq!(partition.name, "STATE");
        assert_eq!(partition.starting_lba, 6);
        assert_eq!(partition.ending_lba, 100);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_rejects_corrupt_entries_crc() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let table = sample_table(&mut table_entries);
        let mut read_entries = [0_u8; ENTRIES_BYTES];
        let mut buf = Vec::new();
        write_primary(&table, sector_count, &mut buf).expect("primary write must succeed");
        let entries_start = 1024_usize;
        if let Some(byte) = buf.get_mut(entries_start) {
            *byte ^= 1;
        }

        // ACT
        let mut reader: &[u8] = &buf;
        let result = read(&mut reader, &mut read_entries);

        // ASSERT
        assert!(matches!(result, Err(GptError::EntriesCrc { .. })));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_rejects_non_gpt_stream() {
        // ARRANGE
        let stream = vec![0_u8; 32 * 1024];
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let mut reader: &[u8] = stream.as_slice();
        let result = read(&mut reader, &mut entries);

        // ASSERT
        assert!(matches!(result, Err(GptError::InvalidSignature)));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_rejects_entries_lba_away_from_lba_2() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let mut header = Table::create(&mut table_entries, sector_count, 512, [0xCD; 16])
            .expect("table must be created")
            .to_header();
        header.entries_lba = Lba::new(u64::MAX);
        let header_sector = header
            .encode(false, sector_count, 512, 0)
            .expect("header must encode");
        assert_eq!(
            header_sector.get(72..80),
            Some(&u64::MAX.to_le_bytes()[..]),
            "entries_lba must be encoded"
        );

        let mut disk = Vec::new();
        disk.extend_from_slice(&[0_u8; 512]);
        disk.extend_from_slice(&header_sector);
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let mut reader: &[u8] = disk.as_slice();
        let result = read(&mut reader, &mut entries);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::PrimaryEntriesNotAtLba2(u64::MAX))
        ));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_rejects_inverted_usable_lba_range() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let entries_crc = crc32fast::hash(&[0_u8; ENTRIES_BYTES]);
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let mut header = Table::create(&mut table_entries, sector_count, 512, [0xCD; 16])
            .expect("table must be created")
            .to_header();
        header.first_usable_lba = Lba::new(
            header
                .last_usable_lba
                .get()
                .checked_add(1)
                .expect("last usable plus one must fit"),
        );
        let header_sector = header
            .encode(false, sector_count, 512, entries_crc)
            .expect("header must encode");

        let mut disk = Vec::new();
        disk.extend_from_slice(&[0_u8; 512]);
        disk.extend_from_slice(&header_sector);
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let mut reader: &[u8] = disk.as_slice();
        let result = read(&mut reader, &mut entries);

        // ASSERT
        assert!(matches!(result, Err(GptError::UsableRangeInverted { .. })));
    }

    #[test]
    fn write_rejects_table_whose_last_usable_exceeds_disk() {
        // ARRANGE
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let table = sample_table(&mut table_entries);
        let mut buf = Vec::new();

        // ACT
        let result = write_primary(&table, 4096, &mut buf);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::LastUsableExceedsDisk { .. })
        ));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_rejects_first_usable_lba_inside_entries_array() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let entries_crc = crc32fast::hash(&[0_u8; ENTRIES_BYTES]);
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let mut header = Table::create(&mut table_entries, sector_count, 512, [0xCD; 16])
            .expect("table must be created")
            .to_header();
        header.first_usable_lba = Lba::new(3);
        let header_sector = header
            .encode(false, sector_count, 512, entries_crc)
            .expect("header must encode");

        let mut disk = Vec::new();
        disk.extend_from_slice(&[0_u8; 512]);
        disk.extend_from_slice(&header_sector);
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let mut reader: &[u8] = disk.as_slice();
        let result = read(&mut reader, &mut entries);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::FirstUsableOverlapsEntries { .. })
        ));
    }

    #[test]
    fn write_primary_rejects_disk_size_overflow() {
        // ARRANGE
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let table = sample_table(&mut table_entries);
        let mut buf = Vec::new();

        // ACT
        let result = write_primary(&table, u64::MAX, &mut buf);

        // ASSERT
        assert!(matches!(result, Err(GptError::DiskSizeOverflow)));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_uses_last_usable_lba_from_header() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let table = sample_table(&mut table_entries);
        let mut read_entries = [0_u8; ENTRIES_BYTES];
        let mut buf = Vec::new();
        write_primary(&table, sector_count, &mut buf).expect("primary write must succeed");

        // ACT
        let mut reader: &[u8] = &buf;
        let reread = read(&mut reader, &mut read_entries).expect("table must be readable");

        // ASSERT
        assert_eq!(reread.last_usable_lba(), table.last_usable_lba());
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_probes_4096_byte_sectors() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let entries = [0_u8; ENTRIES_BYTES];
        let entries_crc = crc32fast::hash(&entries);
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let header = Table::create(&mut table_entries, sector_count, 4096, [0xCD; 16])
            .expect("table must be created")
            .to_header()
            .encode(false, sector_count, 4096, entries_crc)
            .expect("header must encode");

        let mut disk = Vec::new();
        disk.extend_from_slice(&[0_u8; 4096]);
        disk.extend_from_slice(&header);
        disk.resize(8192_usize + ENTRIES_BYTES, 0);
        if let Some(dst) = disk.get_mut(8192_usize..8192_usize + ENTRIES_BYTES) {
            dst.copy_from_slice(&entries);
        }
        let mut read_entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let mut reader: &[u8] = &disk;
        let table =
            read(&mut reader, &mut read_entries).expect("4096-byte sector GPT must be readable");

        // ASSERT
        assert_eq!(table.sector_size(), 4096);
        assert!(!table.has_used_partitions());
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_rejects_truncated_stream_while_skipping() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let entries = [0_u8; ENTRIES_BYTES];
        let entries_crc = crc32fast::hash(&entries);
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let header = Table::create(&mut table_entries, sector_count, 4096, [0xCD; 16])
            .expect("table must be created")
            .to_header()
            .encode(false, sector_count, 4096, entries_crc)
            .expect("header must encode");

        let mut disk = Vec::new();
        disk.extend_from_slice(&[0_u8; 4096]);
        disk.extend_from_slice(&header);
        let mut read_entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let mut reader: &[u8] = disk.as_slice();
        let result = read(&mut reader, &mut read_entries);

        // ASSERT
        assert!(matches!(result, Err(GptError::StreamEnded)));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn validate_geometry_rejects_foreign_entries_geometry() {
        // ARRANGE
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let header = Table::create(&mut table_entries, 16 * 2048, 512, [0xCD; 16])
            .expect("table must be created")
            .to_header();

        // ACT
        let wrong_count = {
            let mut other = header;
            other.entries_count = 64;
            validate_geometry(&other, 512)
        };
        let wrong_size = {
            let mut other = header;
            other.entries_size = 256;
            validate_geometry(&other, 512)
        };

        // ASSERT
        assert!(matches!(
            wrong_count,
            Err(GptError::UnsupportedEntryCount(64))
        ));
        assert!(matches!(
            wrong_size,
            Err(GptError::UnsupportedEntrySize(256))
        ));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn entries_region_of_a_disk_with_unused_slots_is_consistent() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let mut table = sample_table(&mut table_entries);
        table.set_partition(
            2,
            &Partition {
                type_guid: LINUX_FS_GUID,
                unique_guid: [0xBC; 16],
                starting_lba: 4096,
                ending_lba: 8191,
                attributes: 0,
                name: name("STATE"),
            },
        );
        let mut buf = Vec::new();
        let mut read_entries = [0_u8; ENTRIES_BYTES];

        // ACT
        write_primary(&table, sector_count, &mut buf).expect("primary write must succeed");
        let mut reader: &[u8] = &buf;
        let reread = read(&mut reader, &mut read_entries).expect("table must be readable");

        // ASSERT
        let used: Vec<_> = reread.partitions().collect();
        assert_eq!(used.len(), 2);
        assert_eq!(used.first().map(|entry| entry.0), Some(1));
        assert_eq!(used.get(1).map(|entry| entry.0), Some(2));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_backup_recovers_the_table_after_primary_damage() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let table = sample_table(&mut table_entries);
        let mut read_entries = [0_u8; ENTRIES_BYTES];
        let backup_start = backup_offset(sector_count, 512).expect("backup offset");
        let mut disk = Vec::new();
        write_primary(&table, sector_count, &mut disk).expect("primary write must succeed");
        disk.resize(usize::try_from(backup_start).unwrap_or(0), 0);
        write_backup(&table, sector_count, &mut disk).expect("backup write must succeed");
        if let Some(byte) = disk.get_mut(512 + 40) {
            *byte ^= 1;
        }

        // ACT
        let mut reader: &[u8] = &disk;
        assert!(
            read(&mut reader, &mut read_entries).is_err(),
            "the corrupted primary header must not be read"
        );
        let start = usize::try_from(backup_start).unwrap_or(0);
        let mut reader: &[u8] = disk.get(start..).unwrap_or(&[]);
        let recovered = read_backup(&mut reader, sector_count, 512, &mut read_entries)
            .expect("the backup copy must be readable");

        // ASSERT
        let partition = recovered.partition(1).expect("partition must exist");
        assert_eq!(partition.type_guid, EFI_GUID);
        assert_eq!(partition.starting_lba, 2048);
        assert_eq!(partition.ending_lba, 4095);
        assert_eq!(partition.name, "EFI");
        assert_eq!(recovered.sector_size(), 512);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_backup_rejects_corrupt_entries() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let table = sample_table(&mut table_entries);
        let mut read_entries = [0_u8; ENTRIES_BYTES];
        let backup_start = backup_offset(sector_count, 512).expect("backup offset");
        let start = usize::try_from(backup_start).unwrap_or(0);
        let mut disk = Vec::new();
        write_primary(&table, sector_count, &mut disk).expect("primary write must succeed");
        disk.resize(start, 0);
        write_backup(&table, sector_count, &mut disk).expect("backup write must succeed");
        if let Some(byte) = disk.get_mut(start) {
            *byte ^= 1;
        }

        // ACT
        let mut reader: &[u8] = disk.get(start..).unwrap_or(&[]);
        let result = read_backup(&mut reader, sector_count, 512, &mut read_entries);

        // ASSERT
        assert!(matches!(result, Err(GptError::EntriesCrc { .. })));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_backup_rejects_a_header_at_the_wrong_entries_lba() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let table = sample_table(&mut table_entries);
        let mut read_entries = [0_u8; ENTRIES_BYTES];
        let backup_start = backup_offset(sector_count, 512).expect("backup offset");
        let start = usize::try_from(backup_start).unwrap_or(0);
        let header_at = start + ENTRIES_BYTES;
        let mut disk = Vec::new();
        write_primary(&table, sector_count, &mut disk).expect("primary write must succeed");
        disk.resize(start, 0);
        write_backup(&table, sector_count, &mut disk).expect("backup write must succeed");
        let wrong_lba = 5_u64;
        if let Some(field) = disk.get_mut(header_at + 72..header_at + 80) {
            field.copy_from_slice(&wrong_lba.to_le_bytes());
        }
        let mut protected = [0_u8; 92];
        if let Some(source) = disk.get(header_at..header_at + 92) {
            protected.copy_from_slice(source);
        }
        if let Some(crc) = protected.get_mut(16..20) {
            crc.copy_from_slice(&[0_u8; 4]);
        }
        let header_crc = crc32fast::hash(&protected);
        if let Some(field) = disk.get_mut(header_at + 16..header_at + 20) {
            field.copy_from_slice(&header_crc.to_le_bytes());
        }

        // ACT
        let mut reader: &[u8] = disk.get(start..).unwrap_or(&[]);
        let result = read_backup(&mut reader, sector_count, 512, &mut read_entries);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::BackupEntriesLba { actual: 5, .. })
        ));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_backup_reads_a_4096_byte_sector_table() {
        // ARRANGE
        let sector_count = 256;
        let sector_size = 4096;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let mut table = Table::create(&mut table_entries, sector_count, sector_size, [0xCD; 16])
            .expect("table must be created");
        table.set_partition(
            1,
            &Partition {
                type_guid: EFI_GUID,
                unique_guid: [0xAB; 16],
                starting_lba: 6,
                ending_lba: 100,
                attributes: 0,
                name: name("EFI"),
            },
        );
        let backup_start = backup_offset(sector_count, sector_size).expect("backup offset");
        let start = usize::try_from(backup_start).unwrap_or(0);
        let mut disk = Vec::new();
        write_primary(&table, sector_count, &mut disk).expect("primary write must succeed");
        disk.resize(start, 0);
        write_backup(&table, sector_count, &mut disk).expect("backup write must succeed");
        if let Some(byte) = disk.get_mut(4096 + 40) {
            *byte ^= 1;
        }
        let mut read_entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let mut reader: &[u8] = disk.get(start..).unwrap_or(&[]);
        let recovered = read_backup(&mut reader, sector_count, sector_size, &mut read_entries)
            .expect("the 4096-byte sector backup must be readable");

        // ASSERT
        assert_eq!(recovered.sector_size(), 4096);
        assert_eq!(recovered.partition(1).expect("partition").name, "EFI");
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_backup_handles_non_power_of_two_sectors() {
        // ARRANGE
        let sector_count = 1000;
        let sector_size = 520;
        let mut table_entries = [0_u8; ENTRIES_BYTES];
        let mut table = Table::create(&mut table_entries, sector_count, sector_size, [0xCD; 16])
            .expect("table must be created");
        table.set_partition(
            1,
            &Partition {
                type_guid: EFI_GUID,
                unique_guid: [0xAB; 16],
                starting_lba: 34,
                ending_lba: 100,
                attributes: 0,
                name: name("EFI"),
            },
        );
        let backup_start = backup_offset(sector_count, sector_size).expect("backup offset");
        let start = usize::try_from(backup_start).unwrap_or(0);
        let mut disk = Vec::new();
        write_primary(&table, sector_count, &mut disk).expect("primary write must succeed");
        disk.resize(start, 0);
        write_backup(&table, sector_count, &mut disk).expect("backup write must succeed");
        let mut read_entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let mut reader: &[u8] = disk.get(start..).unwrap_or(&[]);
        let recovered = read_backup(&mut reader, sector_count, sector_size, &mut read_entries)
            .expect("520-byte sector backup must skip the entries padding");

        // ASSERT
        assert_eq!(recovered.sector_size(), 520);
        assert_eq!(recovered.partition(1).expect("partition").name, "EFI");
    }
}
