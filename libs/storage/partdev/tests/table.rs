//! Integration tests for reading and writing the on-disk GPT.

pub mod common;

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::os::unix::fs::FileExt as _;

    use gpt::error::GptError;
    use gpt::name::Name;
    use gpt::partition::{LINUX_FS_GUID, Partition};
    use gpt::table::{ENTRIES_BYTES, Table, backup_offset};
    use partdev::error::PartdevError;
    use partdev::table;

    use super::common::{Fixture, gpt_table, read_at};

    // Sector size of the 4Kn image used by the sector-size tests.
    const SECTOR_4K: u64 = 4096;

    #[test]
    fn commit_then_read_round_trips() {
        // ARRANGE
        let fixture = Fixture::new(2048);
        fixture.write_gpt(&["EFI"]);
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let gpt = table::read(fixture.file(), &mut entries).expect("read committed GPT");

        // ASSERT
        let partition = gpt.partition(1).expect("partition 1");
        assert_eq!(partition.name, "EFI");
        assert_eq!(partition.starting_lba, 2048);
    }

    #[test]
    fn commit_places_primary_and_backup_headers() {
        // ARRANGE
        let fixture = Fixture::new(2048);
        let mut entries = [0_u8; ENTRIES_BYTES];
        let gpt = gpt_table(&mut entries, fixture.sectors(), &["EFI"]);
        let backup_data_offset = gpt
            .backup_data_offset(fixture.sectors())
            .expect("backup offset must compute");
        table::commit(fixture.file(), &gpt, fixture.byte_len()).expect("commit");

        // ACT
        let entries_bytes = u64::try_from(ENTRIES_BYTES).unwrap_or(0);
        let primary = read_at(fixture.file(), 512, 8);
        let backup = read_at(
            fixture.file(),
            backup_data_offset.saturating_add(entries_bytes),
            8,
        );

        // ASSERT
        assert_eq!(primary.as_slice(), b"EFI PART", "primary header at byte 0");
        assert_eq!(
            backup.as_slice(),
            b"EFI PART",
            "backup header before the end"
        );
        assert_eq!(
            backup_data_offset.saturating_add(entries_bytes),
            fixture.sectors().saturating_sub(1).saturating_mul(512),
            "the backup header lands in the last sector"
        );
    }

    #[test]
    fn commit_places_the_backup_gpt_in_the_table_sector_units() {
        // ARRANGE
        let fixture = Fixture::new(2048);
        let byte_len = fixture.byte_len();
        let sectors = byte_len.checked_div(SECTOR_4K).unwrap_or(0);
        let mut entries = [0_u8; ENTRIES_BYTES];
        let gpt = Table::create(&mut entries, sectors, SECTOR_4K, [0xCD; 16]).expect("table");
        let backup_data_offset = gpt
            .backup_data_offset(sectors)
            .expect("backup offset must compute");
        let backup_header_offset =
            backup_data_offset.saturating_add(u64::try_from(ENTRIES_BYTES).unwrap_or(0));

        // ACT
        table::commit(fixture.file(), &gpt, byte_len).expect("commit");

        // ASSERT
        assert_eq!(
            read_at(fixture.file(), backup_header_offset, 8).as_slice(),
            b"EFI PART",
            "the backup header must sit where a 4096-byte sector layout puts it"
        );
        assert_eq!(
            backup_header_offset,
            sectors.saturating_sub(1).saturating_mul(SECTOR_4K),
            "the backup header must land in the last 4096-byte sector"
        );
    }

    #[test]
    fn commit_rejects_zero_device_size() {
        // ARRANGE
        let fixture = Fixture::new(2048);
        let mut entries = [0_u8; ENTRIES_BYTES];
        let gpt = gpt_table(&mut entries, fixture.sectors(), &["EFI"]);

        // ACT
        let result = table::commit(fixture.file(), &gpt, 0);

        // ASSERT
        assert!(
            matches!(result, Err(PartdevError::DeviceTooSmall)),
            "a device without a single sector would place the backup GPT at byte 0"
        );
    }

    #[test]
    fn commit_rejects_device_smaller_than_one_table_sector() {
        // ARRANGE
        let fixture = Fixture::new(2048);
        let mut entries = [0_u8; ENTRIES_BYTES];
        let gpt = Table::create(&mut entries, 256, SECTOR_4K, [0xCD; 16]).expect("table");
        let device_size = SECTOR_4K - 1;

        // ACT
        let result = table::commit(fixture.file(), &gpt, device_size);

        // ASSERT
        assert!(
            matches!(result, Err(PartdevError::DeviceTooSmall)),
            "{device_size} bytes are less than one 4096-byte sector"
        );
    }

    #[test]
    fn commit_leaves_the_file_cursor_unchanged() {
        // ARRANGE
        let fixture = Fixture::new(2048);
        let mut entries = [0_u8; ENTRIES_BYTES];
        let gpt = gpt_table(&mut entries, fixture.sectors(), &["EFI"]);
        let mut file = fixture.file();
        let mut probe = [0_u8; 1];
        file.read_exact(&mut probe)
            .expect("advance cursor to offset 1");

        // ACT
        table::commit(file, &gpt, fixture.byte_len()).expect("commit");

        // ASSERT
        let expected = usize::try_from(fixture.byte_len())
            .unwrap_or(0)
            .saturating_sub(1);
        let mut rest = vec![0_u8; expected];
        file.read_exact(&mut rest)
            .expect("the cursor must stay at offset 1 across commit");
        assert_eq!(
            file.read(&mut [0_u8; 1]).expect("probe end of file"),
            0,
            "commit must not move the file cursor from offset 1"
        );
    }

    #[test]
    fn read_on_blank_file_errors() {
        // ARRANGE
        let fixture = Fixture::new(2048);
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let result = table::read(fixture.file(), &mut entries);

        // ASSERT
        assert!(
            matches!(result, Err(PartdevError::Table(GptError::InvalidSignature))),
            "a blank device carries no GPT"
        );
    }

    #[test]
    fn read_on_a_device_too_small_for_a_backup_errors_with_invalid_signature() {
        // ARRANGE
        let fixture = Fixture::new(20);
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let result = table::read(fixture.file(), &mut entries);

        // ASSERT
        assert!(
            matches!(result, Err(PartdevError::Table(GptError::InvalidSignature))),
            "a device too small for a GPT must not turn the missing signature into an I/O error"
        );
    }

    #[test]
    fn read_falls_back_to_the_backup_gpt() {
        // ARRANGE
        let fixture = Fixture::new(2048);
        fixture.write_gpt(&["EFI"]);
        corrupt(fixture.file(), 512);
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let gpt = table::read(fixture.file(), &mut entries).expect("read the backup GPT");

        // ASSERT
        let partition = gpt.partition(1).expect("partition 1");
        assert_eq!(partition.name, "EFI");
        assert_eq!(partition.starting_lba, 2048);
    }

    #[test]
    fn read_falls_back_to_the_backup_gpt_with_4096_byte_sectors() {
        // ARRANGE
        let fixture = Fixture::new(2048);
        let byte_len = fixture.byte_len();
        let sectors = byte_len.checked_div(SECTOR_4K).unwrap_or(0);
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut gpt =
            Table::create(&mut entries, sectors, SECTOR_4K, [0xCD; 16]).expect("create table");
        gpt.set_partition(
            1,
            &Partition {
                type_guid: LINUX_FS_GUID,
                unique_guid: [0xAB; 16],
                starting_lba: 6,
                ending_lba: 100,
                attributes: 0,
                name: Name::new("EFI").expect("valid name"),
            },
        );
        table::commit(fixture.file(), &gpt, byte_len).expect("commit");
        corrupt(fixture.file(), SECTOR_4K + 40);
        let mut read_entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let table = table::read(fixture.file(), &mut read_entries).expect("read the backup GPT");

        // ASSERT
        assert_eq!(table.sector_size(), SECTOR_4K);
        assert_eq!(table.partition(1).expect("partition 1").name, "EFI");
    }

    #[test]
    fn read_reports_the_damaged_copy_when_both_are_corrupt() {
        // ARRANGE
        let fixture = Fixture::new(2048);
        fixture.write_gpt(&["EFI"]);
        corrupt(fixture.file(), 512);
        let backup_header = backup_offset(fixture.sectors(), 512)
            .expect("backup offset must compute")
            .saturating_add(u64::try_from(ENTRIES_BYTES).unwrap_or(0));
        corrupt(fixture.file(), backup_header.saturating_add(40));
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let result = table::read(fixture.file(), &mut entries);

        // ASSERT
        assert!(
            matches!(result, Err(PartdevError::Table(GptError::HeaderCrc { .. }))),
            "the damaged backup copy must win over the absent primary signature"
        );
    }

    fn corrupt(file: &std::fs::File, offset: u64) {
        let original = read_at(file, offset, 1);
        let byte = original.first().copied().unwrap_or(0).wrapping_add(1);
        file.write_all_at(&[byte], offset).expect("corrupt byte");
    }
}
