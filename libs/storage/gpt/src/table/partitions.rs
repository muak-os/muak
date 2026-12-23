//! Lazy iterator over the used partition slots of a borrowed entries array.

use core::iter::FusedIterator;

use super::super::partition::Partition;
use super::{ENTRIES_BYTES, ENTRIES_COUNT};

/// Iterator over the used partitions of a GPT entries array.
pub struct Partitions<'a> {
    entries: &'a [u8; ENTRIES_BYTES],
    next: usize,
}

impl<'a> Partitions<'a> {
    pub(crate) const fn new(entries: &'a [u8; ENTRIES_BYTES]) -> Self {
        Self { entries, next: 0 }
    }
}

impl Iterator for Partitions<'_> {
    type Item = (u32, Partition);

    fn next(&mut self) -> Option<Self::Item> {
        let found = (self.next..ENTRIES_COUNT).find_map(|index| {
            let number = u32::try_from(index).ok()?.checked_add(1)?;
            let partition = Partition::decode(number, self.entries)?;
            Some((index, number, partition))
        });
        let Some((index, number, partition)) = found else {
            self.next = ENTRIES_COUNT;
            return None;
        };
        self.next = index.checked_add(1).unwrap_or(ENTRIES_COUNT);

        Some((number, partition))
    }
}

impl FusedIterator for Partitions<'_> {}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;

    use esp::EFI_GUID;

    use super::super::super::name::Name;
    use super::super::super::partition::Partition;
    use super::super::Table;
    use super::*;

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

    #[test]
    fn partitions_yields_used_slots_in_order() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table =
            Table::create(&mut entries, 8 * 2048, 512, [0xCD; 16]).expect("table must be created");
        table.set_partition(1, &partition(2048, 4095, 0xAB, "EFI"));
        table.set_partition(3, &partition(4096, 8191, 0xBC, "BULK"));

        // ACT
        let used: Vec<_> = table.partitions().collect();

        // ASSERT
        assert_eq!(used.len(), 2);
        assert_eq!(
            used.first()
                .map(|entry| (entry.0, entry.1.starting_lba, entry.1.name)),
            Some((1, 2048, name("EFI")))
        );
        assert_eq!(
            used.get(1)
                .map(|entry| (entry.0, entry.1.starting_lba, entry.1.name)),
            Some((3, 4096, name("BULK")))
        );
    }

    #[test]
    fn empty_buffer_yields_none_on_repeated_calls() {
        // ARRANGE
        let entries = [0_u8; ENTRIES_BYTES];
        let mut partitions = Partitions::new(&entries);

        // ACT
        let first = partitions.next();
        let second = partitions.next();

        // ASSERT
        assert!(first.is_none());
        assert!(second.is_none());
    }

    #[test]
    fn exhausted_iterator_keeps_returning_none() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table =
            Table::create(&mut entries, 8 * 2048, 512, [0xCD; 16]).expect("table must be created");
        table.set_partition(1, &partition(2048, 4095, 0xAB, "EFI"));
        let mut partitions = table.partitions();

        // ACT
        let consumed = partitions.next();
        let first_empty = partitions.next();
        let second_empty = partitions.next();

        // ASSERT
        assert!(consumed.is_some());
        assert!(first_empty.is_none());
        assert!(second_empty.is_none());
    }
}
