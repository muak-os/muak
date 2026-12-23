//! In-memory GPT table model: creation, queries, and mutations.

pub mod free;
pub mod partitions;

pub(crate) mod geometry;

use core::fmt;

use self::geometry::{first_usable_lba_for, primary_gpt_region_size, validate_sector_size};
use super::error::{GptError, Result};
use super::header::Gpt;
use super::partition::{Partition, slot_range};
use super::units::{Lba, SectorCount};

/// Size in bytes of the GPT partition entries array.
pub const ENTRIES_BYTES: usize = 0x4000;
/// Number of partition entry slots in a GPT table.
pub(crate) const ENTRIES_COUNT: usize = 128;
/// Size in bytes of a single partition entry that must match `partition::ENTRY_BYTES`.
pub(crate) const ENTRY_SIZE: u32 = 128;

/// An in-memory GPT partition table borrowing its caller-owned entries buffer.
pub struct Table<'a> {
    sector_size: u64,
    disk_guid: [u8; 16],
    first_usable_lba: Lba,
    last_usable_lba: Lba,
    entries: &'a mut [u8; ENTRIES_BYTES],
}

impl<'a> Table<'a> {
    /// Creates a new GPT from known disk geometry, zeroing `entries` first.
    ///
    /// # Errors
    ///
    /// Returns an error when `sector_size` is smaller than 512 bytes or the disk
    /// is too small for a GPT.
    pub fn create(
        entries: &'a mut [u8; ENTRIES_BYTES],
        sector_count: u64,
        sector_size: u64,
        disk_guid: [u8; 16],
    ) -> Result<Self> {
        validate_sector_size(sector_size)?;

        let first_usable = first_usable_lba_for(sector_size);
        let last_usable =
            geometry::last_usable_lba_for(SectorCount::new(sector_count), sector_size)?;
        entries.fill(0);

        Ok(Self {
            sector_size,
            disk_guid,
            first_usable_lba: first_usable,
            last_usable_lba: last_usable,
            entries,
        })
    }

    /// Returns the sector size of the disk.
    #[must_use = "callers need the sector size to convert LBAs to bytes"]
    pub const fn sector_size(&self) -> u64 {
        self.sector_size
    }

    /// Returns the first usable LBA from the GPT header.
    #[must_use = "callers must not place partitions below it"]
    pub const fn first_usable_lba(&self) -> u64 {
        self.first_usable_lba.get()
    }

    /// Returns the last usable LBA from the GPT header.
    #[must_use = "callers must not place partitions above it"]
    pub const fn last_usable_lba(&self) -> u64 {
        self.last_usable_lba.get()
    }

    /// Returns the size in bytes of the primary GPT region
    /// (protective MBR + GPT header + partition entries).
    ///
    /// # Errors
    ///
    /// Returns an error when the byte size of the region overflows.
    #[must_use = "callers need the size to place the first partition"]
    pub fn primary_gpt_size(&self) -> Result<u64> {
        primary_gpt_region_size(self.sector_size)
    }

    /// Validates that this table's usable LBA range fits a disk of `sector_count` sectors.
    ///
    /// # Errors
    ///
    /// Returns an error when the disk is too small for a GPT or when the table's last
    /// usable LBA would overlap the backup partition entries.
    pub fn validate_disk_size(&self, sector_count: u64) -> Result<()> {
        let max_last_usable =
            geometry::last_usable_lba_for(SectorCount::new(sector_count), self.sector_size)?;

        if self.last_usable_lba > max_last_usable {
            return Err(GptError::LastUsableExceedsDisk {
                last: self.last_usable_lba.get(),
                maximum: max_last_usable.get(),
            });
        }

        Ok(())
    }

    /// Returns the byte offset on disk where the backup GPT
    /// (partition entries + header) should be placed.
    ///
    /// # Errors
    ///
    /// Returns an error when the disk cannot hold the backup GPT or the offset overflows.
    #[must_use = "callers need the offset to write the backup GPT"]
    pub fn backup_data_offset(&self, sector_count: u64) -> Result<u64> {
        geometry::backup_offset(SectorCount::new(sector_count), self.sector_size)
    }

    /// Returns `true` when the table contains any used partition.
    #[must_use = "callers must branch on whether the disk is empty"]
    pub fn has_used_partitions(&self) -> bool {
        self.partitions().next().is_some()
    }

    /// Returns the used partition at `number`, if present.
    #[must_use = "callers must handle an empty slot"]
    pub fn partition(&self, number: u32) -> Option<Partition> {
        Partition::decode(number, self.entries)
    }

    /// Returns `true` when `number` refers to a used partition.
    #[must_use = "callers must branch on slot occupancy"]
    pub fn is_partition_used(&self, number: u32) -> bool {
        self.partition(number).is_some()
    }

    /// Returns the highest used partition number, if any.
    #[must_use = "callers need it to size the backup region"]
    pub fn highest_used_partition_number(&self) -> Option<u32> {
        self.partitions().map(|(number, _)| number).max()
    }

    /// Returns the last used ending LBA, if any.
    #[must_use = "callers need it to place new partitions"]
    pub fn last_used_ending_lba(&self) -> Option<u64> {
        self.partitions()
            .map(|(_, partition)| partition.ending_lba)
            .max()
    }

    /// Returns the next free partition number, if any.
    #[must_use = "callers must handle a full table"]
    pub fn next_free_slot(&self) -> Option<u32> {
        (1_u32..=u32::try_from(ENTRIES_COUNT).unwrap_or(0))
            .find(|&number| !self.is_partition_used(number))
    }

    /// Returns the CRC32 of the partition entries array.
    #[must_use = "callers need the CRC to encode the GPT header"]
    pub fn entries_crc(&self) -> u32 {
        crc32fast::hash(self.entries)
    }

    /// Iterates over used partitions as `(number, partition)` pairs.
    #[must_use = "iterating is the only way to observe the partitions"]
    pub const fn partitions(&self) -> partitions::Partitions<'_> {
        partitions::Partitions::new(self.entries)
    }

    /// Iterates over the free LBA regions between used partitions, bounded by the
    /// first and last usable LBAs.
    ///
    /// Used entries are assumed to be well formed and not to overlap; placement
    /// enforces both.
    #[must_use = "iterating is the only way to observe the free space"]
    pub const fn free_regions(&self) -> free::Regions<'_> {
        free::Regions::new(self)
    }

    /// Writes `partition` into slot `number`, ignoring out-of-range numbers.
    pub fn set_partition(&mut self, number: u32, partition: &Partition) {
        if let Some(slot) = slot_range(number).and_then(|range| self.entries.get_mut(range)) {
            partition.encode_into(slot);
        }
    }

    /// Removes the partition at `number`.
    ///
    /// # Errors
    ///
    /// Returns an error when `number` is out of range or the slot is already unused.
    pub fn remove_partition(&mut self, number: u32) -> Result<()> {
        if number == 0 {
            return Err(GptError::InvalidPartitionNumber(number));
        }
        let range = slot_range(number).ok_or(GptError::PartitionNumberOutOfRange(number))?;
        if Partition::decode(number, self.entries).is_none() {
            return Err(GptError::PartitionSlotEmpty(number));
        }
        let slot = self
            .entries
            .get_mut(range)
            .ok_or(GptError::PartitionNumberOutOfRange(number))?;
        slot.fill(0);

        Ok(())
    }

    /// Reconstructs a table over entries already read from disk.
    ///
    /// # Errors
    ///
    /// Returns an error when `sector_size` is smaller than 512 bytes.
    #[cfg(feature = "alloc")]
    pub(crate) fn from_entries(
        entries: &'a mut [u8; ENTRIES_BYTES],
        first_usable_lba: u64,
        last_usable_lba: u64,
        sector_size: u64,
        disk_guid: [u8; 16],
    ) -> Result<Self> {
        validate_sector_size(sector_size)?;

        Ok(Self {
            sector_size,
            disk_guid,
            first_usable_lba: Lba::new(first_usable_lba),
            last_usable_lba: Lba::new(last_usable_lba),
            entries,
        })
    }

    /// Returns the caller-owned partition entries buffer.
    #[must_use = "callers need the entries bytes to compute the entries CRC"]
    pub(crate) const fn entries(&self) -> &[u8; ENTRIES_BYTES] {
        self.entries
    }

    /// Returns the header fields used when encoding this table.
    #[must_use = "callers need the header to encode the table"]
    pub(crate) fn to_header(&self) -> Gpt {
        Gpt {
            entries_lba: Lba::new(2),
            first_usable_lba: self.first_usable_lba,
            last_usable_lba: self.last_usable_lba,
            disk_guid: self.disk_guid,
            entries_count: u32::try_from(ENTRIES_COUNT).unwrap_or(0),
            entries_size: ENTRY_SIZE,
        }
    }
}

impl fmt::Debug for Table<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Table")
            .field("sector_size", &self.sector_size)
            .field("disk_guid", &self.disk_guid)
            .field("first_usable_lba", &self.first_usable_lba)
            .field("last_usable_lba", &self.last_usable_lba)
            .field("used_partitions", &self.partitions().count())
            .finish()
    }
}

/// Returns the highest LBA a partition may occupy on a disk with this geometry.
///
/// # Errors
///
/// Returns an error when `sector_size` is smaller than 512 bytes or the disk is
/// too small for a GPT.
pub fn last_usable_lba_for(sector_count: u64, sector_size: u64) -> Result<u64> {
    geometry::last_usable_lba_for(SectorCount::new(sector_count), sector_size).map(Lba::get)
}

/// Returns the byte offset of the backup partition entries for a disk with this geometry.
///
/// # Errors
///
/// Returns an error when the disk cannot hold the backup GPT or the offset overflows.
pub fn backup_offset(sector_count: u64, sector_size: u64) -> Result<u64> {
    geometry::backup_offset(SectorCount::new(sector_count), sector_size)
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::format;
    use alloc::vec::Vec;

    use esp::EFI_GUID;

    use super::super::name::Name;
    use super::super::partition::LINUX_FS_GUID;
    use super::*;

    fn name(source: &str) -> Name {
        Name::new(source).expect("valid name")
    }

    fn create(entries: &mut [u8; ENTRIES_BYTES], sector_count: u64, sector_size: u64) -> Table<'_> {
        Table::create(entries, sector_count, sector_size, [0xCD; 16])
            .expect("table must be created")
    }

    fn efi_partition(starting_lba: u64, ending_lba: u64) -> Partition {
        Partition {
            type_guid: EFI_GUID,
            unique_guid: [0xAB; 16],
            starting_lba,
            ending_lba,
            attributes: 0,
            name: name("EFI"),
        }
    }

    #[test]
    fn create_table_exposes_usable_lba_range() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let table = create(&mut entries, 8 * 2048, 512);

        // ASSERT
        assert!(table.first_usable_lba() > 0);
        assert!(table.last_usable_lba() >= table.first_usable_lba());
    }

    #[test]
    fn create_zeroes_the_entries_buffer() {
        // ARRANGE
        let mut entries = [0xFF_u8; ENTRIES_BYTES];

        // ACT
        let _table = create(&mut entries, 8 * 2048, 512);

        // ASSERT
        assert!(entries.iter().all(|&byte| byte == 0));
    }

    #[test]
    fn sector_size_returns_configured_value() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let table = create(&mut entries, 8 * 2048, 512);

        // ASSERT
        assert_eq!(table.sector_size(), 512);
    }

    #[test]
    fn create_rejects_zero_sector_size() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let result = Table::create(&mut entries, 8 * 2048, 0, [0xCD; 16]);

        // ASSERT
        assert!(matches!(result, Err(GptError::SectorSizeTooSmall(0))));
    }

    #[test]
    fn create_rejects_256_byte_sector_size_and_keeps_entries_untouched() {
        // ARRANGE
        let mut entries = [0xAA_u8; ENTRIES_BYTES];

        // ACT
        let result = Table::create(&mut entries, 8 * 2048, 256, [0xCD; 16]);

        // ASSERT
        assert!(matches!(result, Err(GptError::SectorSizeTooSmall(256))));
        assert!(entries.iter().all(|&byte| byte == 0xAA));
    }

    #[test]
    fn validate_disk_size_rejects_table_larger_than_disk() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let table = create(&mut entries, 8 * 2048, 512);

        // ACT
        let fits = table.validate_disk_size(8 * 2048);
        let too_small = table.validate_disk_size(4096);

        // ASSERT
        fits.expect("matching disk must validate");
        assert!(matches!(
            too_small,
            Err(GptError::LastUsableExceedsDisk { .. })
        ));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn primary_gpt_size_uses_geometry_for_parsed_tables() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let table = Table::from_entries(&mut entries, 2048, 16_318, 512, [0xCD; 16])
            .expect("table must be built");

        // ACT
        let size = table.primary_gpt_size().expect("size must compute");

        // ASSERT
        assert_eq!(size, 34 * 512);
        assert_eq!(
            size,
            crate::plan::primary_gpt_size(512).expect("size must compute")
        );
    }

    #[test]
    fn partitions_returns_only_used_entries() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count, 512);
        table.set_partition(1, &efi_partition(2048, 4095));
        table.set_partition(
            2,
            &Partition {
                type_guid: LINUX_FS_GUID,
                unique_guid: [0xBC; 16],
                starting_lba: 4096,
                ending_lba: 8191,
                attributes: 0,
                name: name("BULK"),
            },
        );

        // ACT
        let used: Vec<_> = table.partitions().collect();

        // ASSERT
        assert_eq!(used.len(), 2);
        assert_eq!(used.first().map(|entry| entry.0), Some(1));
        assert_eq!(used.get(1).map(|entry| entry.0), Some(2));
    }

    #[test]
    fn partition_decodes_the_addressed_slot() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, 8 * 2048, 512);
        table.set_partition(2, &efi_partition(4096, 8191));

        // ACT
        let partition = table.partition(2);

        // ASSERT
        assert_eq!(partition.map(|entry| entry.starting_lba), Some(4096));
        assert!(table.partition(0).is_none());
        assert!(table.partition(1).is_none());
        assert!(table.partition(129).is_none());
    }

    #[test]
    fn highest_used_partition_number_returns_maximum_used_slot() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count, 512);
        table.set_partition(2, &efi_partition(4096, 8191));
        table.set_partition(7, &efi_partition(8192, 12287));

        // ACT
        let highest = table.highest_used_partition_number();

        // ASSERT
        assert_eq!(highest, Some(7));
    }

    #[test]
    fn last_used_ending_lba_returns_farthest_partition_end() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count, 512);
        table.set_partition(1, &efi_partition(2048, 4095));
        table.set_partition(2, &efi_partition(4096, 12287));

        // ACT
        let last_end = table.last_used_ending_lba();

        // ASSERT
        assert_eq!(last_end, Some(12287));
    }

    #[test]
    fn next_free_slot_returns_first_unused_slot() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count, 512);
        table.set_partition(1, &efi_partition(2048, 4095));
        table.set_partition(3, &efi_partition(4096, 8191));

        // ACT
        let next = table.next_free_slot();

        // ASSERT
        assert_eq!(next, Some(2));
    }

    #[test]
    fn remove_partition_clears_used_slot() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count, 512);
        table.set_partition(1, &efi_partition(2048, 4095));

        // ACT
        table
            .remove_partition(1)
            .expect("partition must be removed");

        // ASSERT
        assert!(!table.is_partition_used(1));
        assert!(!table.has_used_partitions());
        assert!(entries.iter().all(|&byte| byte == 0));
    }

    #[test]
    fn table_debug_output_names_the_table_without_the_entries_buffer() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let table = create(&mut entries, 8 * 2048, 512);

        // ACT
        let debug = format!("{table:?}");

        // ASSERT
        assert!(debug.contains("Table"));
        assert!(debug.contains("used_partitions"));
        assert!(debug.len() < 256);
    }

    #[test]
    fn create_rejects_disk_too_small() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let result = Table::create(&mut entries, 10, 512, [0xCD; 16]);

        // ASSERT
        assert!(matches!(result, Err(GptError::DiskTooSmall { .. })));
    }

    #[test]
    fn backup_offset_places_the_backup_entries_before_the_last_sector() {
        // ARRANGE
        let cases = [
            (2048_u64, 512_u64, 1_031_680_u64),
            (256, 4096, 1_028_096),
            (33, 512, 0),
        ];

        // ACT
        for (sector_count, sector_size, expected) in cases {
            let offset =
                backup_offset(sector_count, sector_size).expect("backup offset must compute");

            // ASSERT
            assert_eq!(
                offset, expected,
                "backup offset for {sector_count} sectors of {sector_size} bytes"
            );
        }
        let too_small = backup_offset(32, 512);
        assert!(matches!(
            too_small,
            Err(GptError::DiskTooSmall { sectors: 32 })
        ));
    }

    #[test]
    fn primary_gpt_size_matches_header_geometry() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let table = create(&mut entries, sector_count, 512);

        // ACT
        let size = table.primary_gpt_size().expect("size must compute");

        // ASSERT
        assert_eq!(size, 17_408);
    }

    #[test]
    fn remove_partition_rejects_unused_slot() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count, 512);

        // ACT
        let result = table.remove_partition(1);

        // ASSERT
        assert!(matches!(result, Err(GptError::PartitionSlotEmpty(1))));
    }

    #[test]
    fn remove_partition_rejects_invalid_number() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count, 512);

        // ACT
        let result = table.remove_partition(0);

        // ASSERT
        assert!(matches!(result, Err(GptError::InvalidPartitionNumber(0))));
    }

    #[test]
    fn remove_partition_rejects_out_of_range_number() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count, 512);

        // ACT
        let result = table.remove_partition(129);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::PartitionNumberOutOfRange(129))
        ));
    }

    #[test]
    fn set_partition_ignores_out_of_range_number() {
        // ARRANGE
        let sector_count = 8 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count, 512);

        // ACT
        table.set_partition(0, &efi_partition(2048, 4095));
        table.set_partition(129, &efi_partition(2048, 4095));

        // ASSERT
        assert!(!table.has_used_partitions());
    }
}
