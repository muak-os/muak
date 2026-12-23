//! Free LBA region iteration.

use core::iter::FusedIterator;
use core::ops::RangeInclusive;

use super::super::partition::Partition;
use super::super::units::{Lba, SectorCount};
use super::{ENTRIES_BYTES, ENTRIES_COUNT, Table};

/// Iterator over the free LBA regions of a table.
pub struct Regions<'a> {
    entries: &'a [u8; ENTRIES_BYTES],
    cursor: Lba,
    last_usable: Lba,
    done: bool,
}

impl<'a> Regions<'a> {
    pub(crate) const fn new(table: &'a Table<'_>) -> Self {
        Self {
            entries: table.entries(),
            cursor: Lba::new(table.first_usable_lba()),
            last_usable: Lba::new(table.last_usable_lba()),
            done: false,
        }
    }

    fn next_used(&self) -> Option<Partition> {
        (0..ENTRIES_COUNT)
            .filter_map(|index| {
                let number = u32::try_from(index).ok()?.checked_add(1)?;
                Partition::decode(number, self.entries)
            })
            .filter(|partition| partition.ending_lba >= self.cursor.get())
            .min_by_key(|partition| partition.starting_lba)
    }

    const fn advance(&mut self, next_cursor: Lba) {
        if next_cursor.get() > self.cursor.get() {
            self.cursor = next_cursor;
        } else {
            self.done = true;
        }
    }

    fn take_region(&mut self) -> Option<RangeInclusive<u64>> {
        if self.cursor > self.last_usable {
            self.done = true;
            return None;
        }
        let Some(used) = self.next_used() else {
            self.done = true;
            return Some(self.cursor.get()..=self.last_usable.get());
        };
        let used_start = Lba::new(used.starting_lba);
        let used_end = Lba::new(used.ending_lba);
        let next_cursor = used_end.checked_add(SectorCount::new(1));
        let region = (used_start > self.cursor).then(|| {
            used_start
                .checked_sub(SectorCount::new(1))
                .map(|end| self.cursor.get()..=end.get().min(self.last_usable.get()))
        });
        match next_cursor {
            Some(next_cursor) => self.advance(next_cursor),
            None => self.done = true,
        }

        region.flatten()
    }
}

impl Iterator for Regions<'_> {
    type Item = RangeInclusive<u64>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let mut region = self.take_region();
        while region.is_none() && !self.done {
            region = self.take_region();
        }

        region
    }
}

impl FusedIterator for Regions<'_> {}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;

    use esp::EFI_GUID;

    use super::super::super::name::Name;
    use super::super::super::partition::Partition;
    use super::super::Table;
    use super::*;

    const SECTOR_COUNT: u64 = 8 * 2048;
    const FIRST_USABLE: u64 = 34;
    const LAST_USABLE: u64 = SECTOR_COUNT - 34;
    const FILLED_SLOTS: u32 = 128;
    const FILL_SPAN: u64 = 128;

    fn name(source: &str) -> Name {
        Name::new(source).expect("valid name")
    }

    fn partition(starting_lba: u64, ending_lba: u64, unique: u8, label: &str) -> Partition {
        Partition {
            type_guid: EFI_GUID,
            unique_guid: [unique; 16],
            starting_lba,
            ending_lba,
            attributes: 0,
            name: name(label),
        }
    }

    fn table(entries: &mut [u8; ENTRIES_BYTES]) -> Table<'_> {
        Table::create(entries, SECTOR_COUNT, 512, [0xCD; 16]).expect("table must be created")
    }

    #[test]
    fn empty_table_yields_the_whole_usable_range() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let table = table(&mut entries);

        // ACT
        let regions: Vec<_> = table.free_regions().collect();

        // ASSERT
        assert_eq!(regions, alloc::vec![34..=LAST_USABLE]);
    }

    #[test]
    fn used_partitions_split_the_usable_range() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = table(&mut entries);
        table.set_partition(1, &partition(2048, 4095, 0xAB, "EFI"));
        table.set_partition(2, &partition(8192, 8199, 0xBC, "BULK"));

        // ACT
        let regions: Vec<_> = table.free_regions().collect();

        // ASSERT
        assert_eq!(
            regions,
            alloc::vec![34..=2047, 4096..=8191, 8200..=LAST_USABLE]
        );
    }

    #[test]
    fn partition_starting_at_first_usable_yields_no_leading_region() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = table(&mut entries);
        table.set_partition(1, &partition(34, 1000, 0xAB, "EFI"));

        // ACT
        let regions: Vec<_> = table.free_regions().collect();

        // ASSERT
        assert_eq!(regions, alloc::vec![1001..=LAST_USABLE]);
    }

    #[test]
    fn partition_ending_at_last_usable_yields_no_trailing_region() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = table(&mut entries);
        table.set_partition(1, &partition(16_000, LAST_USABLE, 0xAB, "EFI"));

        // ACT
        let regions: Vec<_> = table.free_regions().collect();

        // ASSERT
        assert_eq!(regions, alloc::vec![34..=15_999]);
    }

    #[test]
    fn partition_covering_the_usable_range_yields_nothing() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = table(&mut entries);
        table.set_partition(1, &partition(34, LAST_USABLE, 0xAB, "EFI"));

        // ACT
        let regions: Vec<_> = table.free_regions().collect();

        // ASSERT
        assert_eq!(regions, Vec::new());
    }

    #[test]
    fn out_of_order_slots_are_reported_in_ascending_lba_order() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = table(&mut entries);
        table.set_partition(3, &partition(2048, 4095, 0xAB, "LATE"));
        table.set_partition(1, &partition(8192, 8199, 0xBC, "EARLY"));

        // ACT
        let regions: Vec<_> = table.free_regions().collect();

        // ASSERT
        assert_eq!(
            regions,
            alloc::vec![34..=2047, 4096..=8191, 8200..=LAST_USABLE]
        );
    }

    #[test]
    fn entry_above_last_usable_does_not_extend_the_region() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = table(&mut entries);
        table.set_partition(1, &partition(20_000, 20_010, 0xAB, "PAST"));

        // ACT
        let regions: Vec<_> = table.free_regions().collect();

        // ASSERT
        assert_eq!(regions, alloc::vec![FIRST_USABLE..=LAST_USABLE]);
    }

    #[test]
    fn entry_straddling_first_usable_is_not_reported_free() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = table(&mut entries);
        table.set_partition(1, &partition(10, 1000, 0xAB, "LOW"));

        // ACT
        let regions: Vec<_> = table.free_regions().collect();

        // ASSERT
        assert_eq!(regions, alloc::vec![1001..=LAST_USABLE]);
    }

    #[test]
    fn one_lba_usable_range_yields_a_single_lba() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let table =
            Table::create(&mut entries, 68, 512, [0xCD; 16]).expect("table must be created");
        let regions: Vec<_> = table.free_regions().collect();

        // ASSERT
        assert_eq!(table.first_usable_lba(), FIRST_USABLE);
        assert_eq!(table.last_usable_lba(), FIRST_USABLE);
        assert_eq!(regions, alloc::vec![FIRST_USABLE..=FIRST_USABLE]);
    }

    #[test]
    fn single_lba_partition_splits_the_range() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = table(&mut entries);
        table.set_partition(1, &partition(2048, 2048, 0xAB, "ONE"));

        // ACT
        let regions: Vec<_> = table.free_regions().collect();

        // ASSERT
        assert_eq!(
            regions,
            alloc::vec![FIRST_USABLE..=2047, 2049..=LAST_USABLE]
        );
    }

    #[test]
    fn a_full_table_yields_nothing() {
        // ARRANGE
        // 128 slots of 128 LBAs over-cover the 16_317 usable LBAs, so the last end is clamped.
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = table(&mut entries);
        for slot in 1..=FILLED_SLOTS {
            let start = FIRST_USABLE + u64::from(slot - 1) * FILL_SPAN;
            let end = (start + FILL_SPAN - 1).min(LAST_USABLE);
            table.set_partition(slot, &partition(start, end, 0xAB, "FILL"));
        }

        // ACT
        let regions: Vec<_> = table.free_regions().collect();

        // ASSERT
        assert_eq!(regions, Vec::new());
    }

    #[test]
    fn exhausted_iterator_keeps_returning_none() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let table = table(&mut entries);
        let mut regions = table.free_regions();

        // ACT
        let consumed = regions.next();
        let first_empty = regions.next();
        let second_empty = regions.next();

        // ASSERT
        assert_eq!(consumed, Some(34..=LAST_USABLE));
        assert!(first_empty.is_none());
        assert!(second_empty.is_none());
    }

    #[test]
    fn exhausted_multi_region_iterator_keeps_returning_none() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table = table(&mut entries);
        table.set_partition(1, &partition(2048, 4095, 0xAB, "EFI"));
        table.set_partition(2, &partition(8192, 8199, 0xBC, "BULK"));
        let mut regions = table.free_regions();

        // ACT
        let consumed: Vec<_> = regions.by_ref().collect();
        let first_empty = regions.next();
        let second_empty = regions.next();

        // ASSERT
        assert_eq!(
            consumed,
            alloc::vec![34..=2047, 4096..=8191, 8200..=LAST_USABLE]
        );
        assert!(first_empty.is_none());
        assert!(second_empty.is_none());
    }
}
