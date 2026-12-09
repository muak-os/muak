//! GPT partition placement policy and request types.

use super::error::{GptError, PlacementError, Result};
use super::name::Name;
use super::partition::Partition;
use super::table::{ENTRIES_COUNT, Table};

/// The standard 1 MiB partition alignment in 512-byte sectors.
pub const ALIGN_1_MIB_SECTORS: u64 = 2048;

/// Selects how a partition slot should be chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// Automatically select the first available slot.
    Auto,
    /// Use the exact slot number given.
    Exact(u32),
}

/// Selects how a partition start LBA should be chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// Start at the first usable LBA.
    FirstUsable,
    /// Start after the last used partition.
    AfterLastUsed,
    /// Start at or after the given LBA.
    AtOrAfter(u64),
    /// Start after the partition with the given number.
    AfterPartition(u32),
}

/// Selects how a partition size should be chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    /// Size in bytes.
    Bytes(u64),
    /// Size in LBAs (512-byte sectors).
    Lbas(u64),
    /// Fill to the last usable LBA.
    FillToLastUsable,
}

/// Returns the resolved partition placement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    /// Partition number (1-based index).
    pub number: u32,
    /// The resolved partition entry.
    pub partition: Partition,
}

/// Describes one checked placement request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacementRequest<'a> {
    /// How the partition slot is chosen.
    pub slot: Slot,
    /// How the partition start LBA is chosen.
    pub start: Start,
    /// How the partition size is chosen.
    pub size: Size,
    /// Alignment boundary in LBAs.
    pub alignment_lba: u64,
    /// GPT partition type GUID.
    pub type_guid: [u8; 16],
    /// Unique partition GUID.
    pub unique_guid: [u8; 16],
    /// Partition attributes bitfield.
    pub attributes: u64,
    /// Partition name.
    pub name: &'a str,
}

impl<'a> PlacementRequest<'a> {
    /// Places one partition into `table` using checked alignment and range rules.
    ///
    /// # Errors
    ///
    /// Returns an error when the name is invalid or slot selection, sizing,
    /// alignment, or range validation fails.
    pub fn place(&self, table: &mut Table<'_>, sector_size: u64) -> Result<Placement> {
        let name = Name::new(self.name)?;
        let number = match self.slot {
            Slot::Auto => table.next_free_slot().ok_or(PlacementError::NoFreeSlot)?,
            Slot::Exact(number) => resolve_exact_slot(table, number)?,
        };

        let anchor = resolve_start_anchor(table, self.start)?;
        let start = anchor.next_multiple_of(self.alignment_lba);
        let end = resolve_end_lba(table, start, self.size, sector_size)?;
        validate_partition_range(table, number, start, end)?;

        let partition = Partition {
            type_guid: self.type_guid,
            unique_guid: self.unique_guid,
            starting_lba: start,
            ending_lba: end,
            attributes: self.attributes,
            name,
        };
        table.set_partition(number, &partition);

        Ok(Placement { number, partition })
    }

    /// Creates a placement request with the project defaults.
    #[must_use = "dropping it discards the placement request"]
    pub const fn new(
        type_guid: [u8; 16],
        unique_guid: [u8; 16],
        name: &'a str,
        size: Size,
    ) -> Self {
        Self {
            slot: Slot::Auto,
            start: Start::FirstUsable,
            size,
            alignment_lba: ALIGN_1_MIB_SECTORS,
            type_guid,
            unique_guid,
            attributes: 0,
            name,
        }
    }

    /// Overrides the partition slot selection.
    #[must_use = "dropping it discards the slot override"]
    pub const fn slot(mut self, slot: Slot) -> Self {
        self.slot = slot;

        self
    }

    /// Overrides the partition start selection.
    #[must_use = "dropping it discards the start override"]
    pub const fn start(mut self, start: Start) -> Self {
        self.start = start;

        self
    }
}

fn resolve_start_anchor(table: &Table<'_>, start: Start) -> Result<u64> {
    match start {
        Start::FirstUsable => Ok(table.first_usable_lba()),
        Start::AfterLastUsed => {
            let Some(lba) = table.last_used_ending_lba() else {
                return Ok(table.first_usable_lba());
            };
            Ok(lba
                .checked_add(1)
                .ok_or(PlacementError::StartOverflowAfterLastUsed)?)
        }
        Start::AtOrAfter(lba) => Ok(lba),
        Start::AfterPartition(number) => {
            let partition = table
                .partition(number)
                .ok_or(PlacementError::MissingPartition(number))?;
            let next = partition
                .ending_lba
                .checked_add(1)
                .ok_or(PlacementError::StartOverflowAfterPartition(number))?;

            Ok(next)
        }
    }
}

fn resolve_exact_slot(table: &Table<'_>, number: u32) -> Result<u32> {
    let index = usize::try_from(number).unwrap_or(0);
    if !(1..=ENTRIES_COUNT).contains(&index) {
        return Err(GptError::PartitionNumberOutOfRange(number));
    }
    if table.is_partition_used(number) {
        return Err(PlacementError::SlotInUse(number).into());
    }

    Ok(number)
}

fn resolve_end_lba(table: &Table<'_>, start: u64, size: Size, sector_size: u64) -> Result<u64> {
    match size {
        Size::Bytes(bytes) => {
            let lbas = nonzero_lbas(bytes.div_ceil(sector_size))?;
            checked_end_lba(start, lbas)
        }
        Size::Lbas(lbas) => {
            let lbas = nonzero_lbas(lbas)?;
            checked_end_lba(start, lbas)
        }
        Size::FillToLastUsable => Ok(table.last_usable_lba()),
    }
}

fn validate_partition_range(table: &Table<'_>, number: u32, start: u64, end: u64) -> Result<()> {
    if start > end {
        return Err(PlacementError::StartAfterEnd { number, start, end }.into());
    }
    if start < table.first_usable_lba() {
        return Err(PlacementError::BeforeFirstUsable {
            number,
            start,
            first: table.first_usable_lba(),
        }
        .into());
    }
    if end > table.last_usable_lba() {
        return Err(PlacementError::AfterLastUsable {
            number,
            end,
            last: table.last_usable_lba(),
        }
        .into());
    }

    if let Some(existing) = table.partitions().find_map(|(n, entry)| {
        (n != number && start <= entry.ending_lba && end >= entry.starting_lba).then_some(n)
    }) {
        return Err(PlacementError::Overlap { number, existing }.into());
    }

    Ok(())
}

fn checked_end_lba(start: u64, lbas: u64) -> Result<u64> {
    start
        .checked_add(lbas.saturating_sub(1))
        .ok_or(PlacementError::EndOverflow.into())
}

fn nonzero_lbas(lbas: u64) -> Result<u64> {
    if lbas != 0 {
        return Ok(lbas);
    }

    Err(PlacementError::ZeroSize.into())
}

#[cfg(test)]
#[cfg(feature = "std")]
mod tests {
    use esp::EFI_GUID;

    use super::super::error::GptError;
    use super::super::name::Name;
    use super::super::partition::{LINUX_FS_GUID, Partition};
    use super::super::table::{ENTRIES_BYTES, ENTRIES_COUNT};
    use super::*;

    fn name(source: &str) -> Name {
        Name::new(source).expect("valid name")
    }

    fn create(entries: &mut [u8; ENTRIES_BYTES], sector_count: u64) -> Table<'_> {
        Table::create(entries, sector_count, 512, [0xCD; 16]).expect("table must be created")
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

    fn request(
        slot: Slot,
        start: Start,
        size: Size,
        type_guid: [u8; 16],
        name: &str,
    ) -> PlacementRequest<'_> {
        PlacementRequest {
            slot,
            start,
            size,
            alignment_lba: ALIGN_1_MIB_SECTORS,
            type_guid,
            unique_guid: [0xCD; 16],
            attributes: 0,
            name,
        }
    }

    #[test]
    fn request_defaults_to_auto_slot_and_first_usable() {
        // ARRANGE / ACT
        let request = PlacementRequest::new(EFI_GUID, [0xaa; 16], "EFI", Size::Bytes(1024 * 1024));

        // ASSERT
        assert_eq!(request.slot, Slot::Auto);
        assert_eq!(request.start, Start::FirstUsable);
        assert_eq!(request.alignment_lba, ALIGN_1_MIB_SECTORS);
        assert_eq!(request.attributes, 0);
        assert_eq!(request.name, "EFI");
    }

    #[test]
    fn request_setters_override_slot_and_start() {
        // ARRANGE / ACT
        let request = PlacementRequest::new(EFI_GUID, [0xaa; 16], "EFI", Size::Bytes(1024 * 1024))
            .slot(Slot::Exact(1))
            .start(Start::AtOrAfter(ALIGN_1_MIB_SECTORS));

        // ASSERT
        assert_eq!(request.slot, Slot::Exact(1));
        assert_eq!(request.start, Start::AtOrAfter(ALIGN_1_MIB_SECTORS));
    }

    #[test]
    fn place_partition_aligns_first_usable_request() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);

        // ACT
        let placement = request(
            Slot::Exact(1),
            Start::FirstUsable,
            Size::Bytes(1024 * 1024),
            EFI_GUID,
            "EFI",
        )
        .place(&mut table, 512)
        .expect("placement must succeed");

        // ASSERT
        assert_eq!(placement.number, 1);
        assert!(
            placement
                .partition
                .starting_lba
                .is_multiple_of(ALIGN_1_MIB_SECTORS)
        );
    }

    #[test]
    fn place_partition_after_partition_uses_previous_end() {
        // ARRANGE
        let sector_count = 32 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);
        let first = request(
            Slot::Exact(1),
            Start::FirstUsable,
            Size::Bytes(1024 * 1024),
            EFI_GUID,
            "EFI",
        )
        .place(&mut table, 512)
        .expect("first placement must succeed");

        // ACT
        let second = request(
            Slot::Exact(2),
            Start::AfterPartition(first.number),
            Size::Bytes(1024 * 1024),
            LINUX_FS_GUID,
            "STATE",
        )
        .place(&mut table, 512)
        .expect("second placement must succeed");

        // ASSERT
        assert!(second.partition.starting_lba > first.partition.ending_lba);
        assert!(
            second
                .partition
                .starting_lba
                .is_multiple_of(ALIGN_1_MIB_SECTORS)
        );
    }

    #[test]
    fn place_partition_auto_slot_uses_next_free_slot() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);
        table.set_partition(1, &efi_partition(2048, 4095));

        // ACT
        let placement = request(
            Slot::Auto,
            Start::AfterLastUsed,
            Size::Bytes(1024 * 1024),
            LINUX_FS_GUID,
            "BULK",
        )
        .place(&mut table, 512)
        .expect("placement must succeed");

        // ASSERT
        assert_eq!(placement.number, 2);
    }

    #[test]
    fn place_partition_fill_to_last_usable_extends_to_table_end() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);

        // ACT
        let placement = request(
            Slot::Exact(1),
            Start::FirstUsable,
            Size::FillToLastUsable,
            LINUX_FS_GUID,
            "BULK",
        )
        .place(&mut table, 512)
        .expect("placement must succeed");

        // ASSERT
        assert_eq!(placement.partition.ending_lba, table.last_usable_lba());
    }

    #[test]
    fn place_partition_rejects_overlap() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);
        table.set_partition(1, &efi_partition(2048, 4095));

        // ACT
        let result = request(
            Slot::Exact(2),
            Start::AtOrAfter(2048),
            Size::Lbas(10),
            LINUX_FS_GUID,
            "BAD",
        )
        .place(&mut table, 512);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::Placement(PlacementError::Overlap { .. }))
        ));
    }

    #[test]
    fn place_partition_rejects_used_exact_slot() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);
        table.set_partition(1, &efi_partition(2048, 4095));

        // ACT
        let result = request(
            Slot::Exact(1),
            Start::AfterLastUsed,
            Size::Lbas(10),
            LINUX_FS_GUID,
            "BAD",
        )
        .place(&mut table, 512);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::Placement(PlacementError::SlotInUse(1)))
        ));
    }

    #[test]
    fn place_partition_rejects_exact_slot_zero() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);

        // ACT
        let result = request(
            Slot::Exact(0),
            Start::FirstUsable,
            Size::Lbas(1),
            LINUX_FS_GUID,
            "BULK",
        )
        .place(&mut table, 512);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::PartitionNumberOutOfRange(0))
        ));
        assert!(!table.has_used_partitions());
    }

    #[test]
    fn place_partition_rejects_exact_slot_beyond_the_table() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);
        let too_high = u32::try_from(ENTRIES_COUNT).expect("slot count must fit in u32") + 1;

        // ACT
        let result = request(
            Slot::Exact(too_high),
            Start::FirstUsable,
            Size::Lbas(1),
            LINUX_FS_GUID,
            "BULK",
        )
        .place(&mut table, 512);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::PartitionNumberOutOfRange(number)) if number == too_high
        ));
        assert!(!table.has_used_partitions());
    }

    #[test]
    fn place_partition_auto_slot_rejects_fully_used_table() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);
        let max_slots = u32::try_from(ENTRIES_COUNT).expect("slot count must fit in u32");
        for slot in 1..=max_slots {
            let start = 2048 + (u64::from(slot) - 1) * ALIGN_1_MIB_SECTORS;
            let end = start + 1023;
            table.set_partition(slot, &efi_partition(start, end));
        }

        // ACT
        let result = request(
            Slot::Auto,
            Start::AfterLastUsed,
            Size::Lbas(1),
            LINUX_FS_GUID,
            "OVERFLOW",
        )
        .place(&mut table, 512);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::Placement(PlacementError::NoFreeSlot))
        ));
    }

    #[test]
    fn place_partition_rejects_missing_anchor_partition() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);

        // ACT
        let result = request(
            Slot::Exact(1),
            Start::AfterPartition(9),
            Size::Lbas(1),
            LINUX_FS_GUID,
            "BULK",
        )
        .place(&mut table, 512);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::Placement(PlacementError::MissingPartition(9)))
        ));
    }

    #[test]
    fn place_partition_rejects_zero_size() {
        // ARRANGE
        let sector_count = 16 * 2048;

        for size in [Size::Bytes(0), Size::Lbas(0)] {
            let mut entries = [0_u8; ENTRIES_BYTES];
            let mut table = create(&mut entries, sector_count);

            // ACT
            let result = request(
                Slot::Exact(1),
                Start::FirstUsable,
                size,
                LINUX_FS_GUID,
                "EMPTY",
            )
            .place(&mut table, 512);

            // ASSERT
            assert!(matches!(
                result,
                Err(GptError::Placement(PlacementError::ZeroSize))
            ));
        }
    }

    #[test]
    fn place_partition_rejects_over_long_name_before_mutation() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);
        let long_name = "A".repeat(37);

        // ACT
        let result = request(
            Slot::Auto,
            Start::FirstUsable,
            Size::Lbas(1),
            LINUX_FS_GUID,
            &long_name,
        )
        .place(&mut table, 512);

        // ASSERT
        assert!(matches!(result, Err(GptError::NameTooLong { units: 37 })));
        assert!(!table.is_partition_used(1));
        assert!(!table.has_used_partitions());
    }

    #[test]
    fn place_partition_rejects_start_after_end() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);
        let invalid_start = table.last_usable_lba() + 1;
        let mut req = request(
            Slot::Exact(1),
            Start::AtOrAfter(invalid_start),
            Size::FillToLastUsable,
            LINUX_FS_GUID,
            "PAST-END",
        );
        req.alignment_lba = 1;

        // ACT
        let result = req.place(&mut table, 512);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::Placement(PlacementError::StartAfterEnd { .. }))
        ));
    }

    #[test]
    fn place_partition_rejects_start_before_first_usable() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);
        let invalid_start = table.first_usable_lba() - 1;
        let mut req = request(
            Slot::Exact(1),
            Start::AtOrAfter(invalid_start),
            Size::Lbas(1),
            LINUX_FS_GUID,
            "TOO-EARLY",
        );
        req.alignment_lba = 1;

        // ACT
        let result = req.place(&mut table, 512);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::Placement(
                PlacementError::BeforeFirstUsable { .. }
            ))
        ));
    }

    #[test]
    fn place_partition_rejects_end_after_last_usable() {
        // ARRANGE
        let sector_count = 16 * 2048;
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = create(&mut entries, sector_count);
        let invalid_start = table.last_usable_lba();

        // ACT
        let result = request(
            Slot::Exact(1),
            Start::AtOrAfter(invalid_start),
            Size::Lbas(2),
            LINUX_FS_GUID,
            "TOO-LATE",
        )
        .place(&mut table, 512);

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::Placement(PlacementError::AfterLastUsable { .. }))
        ));
    }
}
