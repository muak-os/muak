//! GPT streaming I/O.

use std::io::{Read, Write};

use super::error::{GptError, Result};
use super::header::GptHeader;
use super::partition::Partition;
use super::protective;
use super::table::{ENTRIES_COUNT, ENTRY_SIZE, Table, entries_sector_count};

/// Total size in bytes of a 128-entry partition entries array.
const ENTRIES_BYTES: usize = 0x4000;

/// Reads a GPT table from a forward-only reader.
///
/// Only the primary GPT copy is read; the backup copy is not consulted.
/// The sector size is probed (512 then 4096 bytes) like the GPT spec allows.
///
/// # Errors
///
/// Returns an error when the stream is truncated, the header or entries are
/// corrupt, or the entries geometry is unsupported.
pub fn read<R: Read>(reader: &mut R) -> Result<Table> {
    let mut buffer = [0_u8; 512];
    reader.read_exact(&mut buffer)?;
    let mut position = 512_u64;

    let mut sector_size = 512_u64;
    reader.read_exact(&mut buffer)?;
    position = position.saturating_add(512);
    if !buffer.starts_with(b"EFI PART") {
        skip(reader, 4096_u64.saturating_sub(position))?;
        position = 4096;
        reader.read_exact(&mut buffer)?;
        position = position.saturating_add(512);
        sector_size = 4096;
    }

    let header = GptHeader::parse(&buffer)?;
    validate_geometry(&header, sector_size)?;

    let entries_offset = header
        .entries_lba
        .checked_mul(sector_size)
        .ok_or(GptError::EntriesLbaOverflow)?;
    if entries_offset > position {
        skip(reader, entries_offset.saturating_sub(position))?;
    }

    let mut entries = [0_u8; ENTRIES_BYTES];
    reader.read_exact(&mut entries)?;
    let computed_crc = crc32fast::hash(&entries);
    if header.entries_crc != computed_crc {
        return Err(GptError::EntriesCrc {
            expected: computed_crc,
            actual: header.entries_crc,
        });
    }

    decode_table(header, sector_size, &entries)
}

/// Writes the protective MBR, GPT header, and partition entries sequentially.
///
/// # Errors
///
/// Returns an error when writing the data fails.
pub fn write_primary<W: Write>(table: &Table, sector_count: u64, writer: &mut W) -> Result<()> {
    let disk_size = sector_count
        .checked_mul(table.sector_size())
        .ok_or(GptError::DiskSizeOverflow)?;
    writer.write_all(&protective::bytes(disk_size, table.sector_size()))?;

    write_region(table, sector_count, false, writer)
}

/// Writes the backup GPT (partition entries + header) sequentially.
///
/// # Errors
///
/// Returns an error when writing the data fails.
pub fn write_backup<W: Write>(table: &Table, sector_count: u64, writer: &mut W) -> Result<()> {
    write_region(table, sector_count, true, writer)
}

fn write_region<W: Write>(
    table: &Table,
    sector_count: u64,
    backup: bool,
    writer: &mut W,
) -> Result<()> {
    table.validate_disk_size(sector_count)?;

    let entries = partition_entries_bytes(table);
    let entries_crc = crc32fast::hash(&entries);
    let header = table
        .to_header()
        .encode(backup, sector_count, table.sector_size(), entries_crc);
    if backup {
        writer.write_all(&entries)?;
    }
    writer.write_all(&header)?;
    if !backup {
        writer.write_all(&entries)?;
    }

    Ok(())
}

fn partition_entries_bytes(table: &Table) -> [u8; ENTRIES_BYTES] {
    let mut buffer = [0_u8; ENTRIES_BYTES];
    for (number, partition) in table.partitions() {
        let encoded = partition.encode();
        let offset = usize::try_from(number.saturating_sub(1))
            .unwrap_or(0)
            .saturating_mul(usize::try_from(ENTRY_SIZE).unwrap_or(0));
        let end = offset.saturating_add(usize::try_from(ENTRY_SIZE).unwrap_or(0));
        if let Some(dst) = buffer.get_mut(offset..end) {
            dst.copy_from_slice(&encoded);
        }
    }

    buffer
}

fn decode_table(
    header: GptHeader,
    sector_size: u64,
    entries: &[u8; ENTRIES_BYTES],
) -> Result<Table> {
    let mut parsed = Vec::with_capacity(ENTRIES_COUNT);
    for chunk in entries.chunks_exact(usize::try_from(ENTRY_SIZE).unwrap_or(0)) {
        let mut entry = [0_u8; 128];
        entry.copy_from_slice(chunk);
        parsed.push(Partition::decode(&entry));
    }

    Table::from_parts(
        header.first_usable_lba,
        header.last_usable_lba,
        header.disk_guid,
        sector_size,
        parsed,
    )
}

fn validate_geometry(header: &GptHeader, sector_size: u64) -> Result<()> {
    if header.entries_count != u32::try_from(ENTRIES_COUNT).unwrap_or(0) {
        return Err(GptError::UnsupportedEntryCount(header.entries_count));
    }
    if header.entries_size != ENTRY_SIZE {
        return Err(GptError::UnsupportedEntrySize(header.entries_size));
    }

    if header.entries_lba != 2 {
        return Err(GptError::PrimaryEntriesNotAtLba2(header.entries_lba));
    }
    if header.first_usable_lba > header.last_usable_lba {
        return Err(GptError::UsableRangeInverted {
            first: header.first_usable_lba,
            last: header.last_usable_lba,
        });
    }

    let minimum_first_usable = 2_u64.saturating_add(entries_sector_count(sector_size));
    if header.first_usable_lba < minimum_first_usable {
        return Err(GptError::FirstUsableOverlapsEntries {
            first: header.first_usable_lba,
            minimum: minimum_first_usable,
        });
    }

    Ok(())
}

fn skip<R: Read>(reader: &mut R, remaining: u64) -> Result<()> {
    let copied = std::io::copy(&mut reader.take(remaining), &mut std::io::sink())?;
    if copied < remaining {
        return Err(GptError::StreamEnded);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use esp::EFI_GUID;

    use super::super::name::Name;
    use super::*;
    use crate::gpt::partition::{LINUX_FS_GUID, Partition};

    fn name(source: &str) -> Name {
        Name::new(source).expect("valid name")
    }

    fn sample_table() -> Table {
        let sector_count = 8 * 2048;
        let mut table =
            Table::create(sector_count, 512, [0xCD; 16]).expect("table must be created");
        table.set_partition(
            1,
            Partition {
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

    #[test]
    fn write_then_read_round_trips_primary() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let table = sample_table();

        // ACT
        let mut buf = Vec::new();
        write_primary(&table, sector_count, &mut buf).expect("primary write must succeed");
        let mut reader: &[u8] = &buf;
        let reread = read(&mut reader).expect("table must be readable");

        // ASSERT
        let partition = reread.partition(1).expect("partition must exist");
        assert_eq!(partition.type_guid, EFI_GUID);
        assert_eq!(partition.starting_lba, 2048);
        assert_eq!(partition.ending_lba, 4095);
        assert_eq!(partition.name, "EFI");
    }

    #[test]
    fn read_accepts_full_disk_image_with_backup_at_end() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let table = sample_table();
        let mut disk = Vec::new();
        write_primary(&table, sector_count, &mut disk).expect("primary write must succeed");
        let backup_offset = table.backup_data_offset(sector_count);
        disk.resize(usize::try_from(backup_offset).unwrap_or(0), 0);
        write_backup(&table, sector_count, &mut disk).expect("backup write must succeed");

        // ACT
        let mut reader: &[u8] = &disk;
        let reread = read(&mut reader).expect("table must be readable");

        // ASSERT
        assert_eq!(reread.partition(1).expect("partition").name, "EFI");
        assert_eq!(
            disk.len(),
            usize::try_from(sector_count.saturating_mul(512)).unwrap_or(0)
        );
    }

    #[test]
    fn primary_and_backup_regions_have_stable_layout() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let table = sample_table();
        let mut primary = Vec::new();
        let mut backup = Vec::new();

        // ACT
        write_primary(&table, sector_count, &mut primary).expect("primary write must succeed");
        write_backup(&table, sector_count, &mut backup).expect("backup write must succeed");

        // ASSERT
        assert_eq!(primary.len(), 512 + 512 + ENTRIES_BYTES);
        assert_eq!(backup.len(), ENTRIES_BYTES + 512);
        assert_eq!(primary.get(512..520), Some(b"EFI PART".as_slice()));
        assert_eq!(
            backup.get(ENTRIES_BYTES..ENTRIES_BYTES + 8),
            Some(b"EFI PART".as_slice())
        );
    }

    #[test]
    fn read_rejects_corrupt_entries_crc() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let table = sample_table();
        let mut buf = Vec::new();
        write_primary(&table, sector_count, &mut buf).expect("primary write must succeed");
        let entries_start = 1024_usize;
        if let Some(byte) = buf.get_mut(entries_start) {
            *byte = byte.wrapping_add(1);
        }

        // ACT
        let mut reader: &[u8] = &buf;
        let result = read(&mut reader);

        // ASSERT
        assert!(matches!(result, Err(GptError::EntriesCrc { .. })));
    }

    #[test]
    fn read_rejects_non_gpt_stream() {
        // ARRANGE
        let stream = vec![0_u8; 32 * 1024];

        // ACT
        let mut reader: &[u8] = stream.as_slice();
        let result = read(&mut reader);

        // ASSERT
        assert!(matches!(result, Err(GptError::InvalidSignature)));
    }

    #[test]
    fn read_rejects_entries_lba_away_from_lba_2() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut header = Table::create(sector_count, 512, [0xCD; 16])
            .expect("table must be created")
            .to_header();
        header.entries_lba = u64::MAX;
        let header_sector = header.encode(false, sector_count, 512, 0);
        assert_eq!(
            header_sector.get(72..80),
            Some(&u64::MAX.to_le_bytes()[..]),
            "entries_lba must be encoded"
        );

        let mut disk = Vec::new();
        disk.extend_from_slice(&[0_u8; 512]);
        disk.extend_from_slice(&header_sector);

        // ACT
        let mut reader: &[u8] = disk.as_slice();
        let result = read(&mut reader);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::PrimaryEntriesNotAtLba2(u64::MAX))
        ));
    }

    #[test]
    fn read_rejects_inverted_usable_lba_range() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let entries_crc = crc32fast::hash(&[0_u8; ENTRIES_BYTES]);
        let mut header = Table::create(sector_count, 512, [0xCD; 16])
            .expect("table must be created")
            .to_header();
        header.first_usable_lba = header.last_usable_lba.saturating_add(1);
        let header_sector = header.encode(false, sector_count, 512, entries_crc);

        let mut disk = Vec::new();
        disk.extend_from_slice(&[0_u8; 512]);
        disk.extend_from_slice(&header_sector);

        // ACT
        let mut reader: &[u8] = disk.as_slice();
        let result = read(&mut reader);

        // ASSERT
        assert!(matches!(result, Err(GptError::UsableRangeInverted { .. })));
    }

    #[test]
    fn write_rejects_table_whose_last_usable_exceeds_disk() {
        // ARRANGE
        let table = sample_table();
        let mut buf = Vec::new();

        // ACT
        let result = write_primary(&table, 4096, &mut buf);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::LastUsableExceedsDisk { .. })
        ));
    }

    #[test]
    fn read_rejects_first_usable_lba_inside_entries_array() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let entries_crc = crc32fast::hash(&[0_u8; ENTRIES_BYTES]);
        let mut header = Table::create(sector_count, 512, [0xCD; 16])
            .expect("table must be created")
            .to_header();
        header.first_usable_lba = 3;
        let header_sector = header.encode(false, sector_count, 512, entries_crc);

        let mut disk = Vec::new();
        disk.extend_from_slice(&[0_u8; 512]);
        disk.extend_from_slice(&header_sector);

        // ACT
        let mut reader: &[u8] = disk.as_slice();
        let result = read(&mut reader);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::FirstUsableOverlapsEntries { .. })
        ));
    }

    #[test]
    fn write_primary_rejects_disk_size_overflow() {
        // ARRANGE
        let table = sample_table();
        let mut buf = Vec::new();

        // ACT
        let result = write_primary(&table, u64::MAX, &mut buf);

        // ASSERT
        assert!(matches!(result, Err(GptError::DiskSizeOverflow)));
    }

    #[test]
    fn read_uses_last_usable_lba_from_header() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let table = sample_table();
        let mut buf = Vec::new();
        write_primary(&table, sector_count, &mut buf).expect("primary write must succeed");

        // ACT
        let mut reader: &[u8] = &buf;
        let reread = read(&mut reader).expect("table must be readable");

        // ASSERT
        assert_eq!(reread.last_usable_lba(), table.last_usable_lba());
    }

    #[test]
    fn read_probes_4096_byte_sectors() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let entries = [0_u8; ENTRIES_BYTES];
        let entries_crc = crc32fast::hash(&entries);
        let header = Table::create(sector_count, 4096, [0xCD; 16])
            .expect("table must be created")
            .to_header()
            .encode(false, sector_count, 4096, entries_crc);

        let mut disk = Vec::new();
        disk.extend_from_slice(&[0_u8; 4096]);
        disk.extend_from_slice(&header);
        disk.resize(8192_usize.saturating_add(ENTRIES_BYTES), 0);
        if let Some(dst) = disk.get_mut(8192_usize..8192_usize.saturating_add(ENTRIES_BYTES)) {
            dst.copy_from_slice(&entries);
        }

        // ACT
        let mut reader: &[u8] = &disk;
        let table = read(&mut reader).expect("4096-byte sector GPT must be readable");

        // ASSERT
        assert_eq!(table.sector_size(), 4096);
        assert!(!table.has_used_partitions());
    }

    #[test]
    fn read_rejects_truncated_stream_while_skipping() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let entries = [0_u8; ENTRIES_BYTES];
        let entries_crc = crc32fast::hash(&entries);
        let header = Table::create(sector_count, 4096, [0xCD; 16])
            .expect("table must be created")
            .to_header()
            .encode(false, sector_count, 4096, entries_crc);

        let mut disk = Vec::new();
        disk.extend_from_slice(&[0_u8; 4096]);
        disk.extend_from_slice(&header);

        // ACT
        let mut reader: &[u8] = disk.as_slice();
        let result = read(&mut reader);

        // ASSERT
        assert!(matches!(result, Err(GptError::StreamEnded)));
    }

    #[test]
    fn validate_geometry_rejects_foreign_entries_geometry() {
        // ARRANGE
        let header = Table::create(16 * 2048, 512, [0xCD; 16])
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

    #[test]
    fn entries_region_of_a_disk_with_unused_slots_is_consistent() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut table = sample_table();
        table.set_partition(
            2,
            Partition {
                type_guid: LINUX_FS_GUID,
                unique_guid: [0xBC; 16],
                starting_lba: 4096,
                ending_lba: 8191,
                attributes: 0,
                name: name("STATE"),
            },
        );
        let mut buf = Vec::new();

        // ACT
        write_primary(&table, sector_count, &mut buf).expect("primary write must succeed");
        let mut reader: &[u8] = &buf;
        let reread = read(&mut reader).expect("table must be readable");

        // ASSERT
        let used = reread.used_partitions();
        assert_eq!(used.len(), 2);
        assert_eq!(used.first().map(|entry| entry.0), Some(1));
        assert_eq!(used.get(1).map(|entry| entry.0), Some(2));
    }
}
