//! Node and leaf building utilities for Btrfs filesystem creation.

use core::mem::size_of;

use super::accessors::{write_disk_key, write_u32};
use super::layout::BTRFS_DEFAULT_NODESIZE_USIZE;
use super::structures::{AsBytes, BtrfsDiskKey, BtrfsHeader, BtrfsItem};
use super::{CopyContext, write_bytes};
use crate::error::{BtrfsError, Result};

// Offset where leaf item data begins after the header and item array.
const BTRFS_LEAF_DATA_OFFSET: usize = 101;

// Maximum number of items a leaf builder can hold.
const MAX_ITEMS: usize = 16;

// Maximum total payload bytes a leaf builder can hold.
const MAX_PAYLOAD: usize = 4096;

// Metadata and payload range for one leaf item.
#[derive(Debug, Clone, Copy)]
struct LeafEntry {
    objectid: u64,
    type_: u8,
    offset: u64,
    data_start: usize,
    data_len: usize,
}

impl LeafEntry {
    const EMPTY: Self = Self {
        objectid: 0,
        type_: 0,
        offset: 0,
        data_start: 0,
        data_len: 0,
    };
}

// Builds Btrfs leaf nodes with properly sorted items.
#[derive(Debug)]
pub(super) struct LeafBuilder {
    entries: [LeafEntry; MAX_ITEMS],
    count: usize,
    data: [u8; MAX_PAYLOAD],
    data_len: usize,
}

impl LeafBuilder {
    // Create a new empty leaf builder.
    #[must_use = "the builder must be used to produce the leaf"]
    pub(super) const fn new() -> Self {
        Self {
            entries: [LeafEntry::EMPTY; MAX_ITEMS],
            count: 0,
            data: [0; MAX_PAYLOAD],
            data_len: 0,
        }
    }

    // Number of items currently added to the leaf.
    #[must_use = "callers need the item count to size the leaf header"]
    pub(super) const fn item_count(&self) -> usize {
        self.count
    }

    // Add an item with a raw payload to the leaf.
    pub(super) fn add_item(
        &mut self,
        objectid: u64,
        type_: u8,
        offset: u64,
        data: &[u8],
    ) -> Result<()> {
        let end = self
            .data_len
            .checked_add(data.len())
            .ok_or(BtrfsError::Mkfs("leaf data size overflow"))?;
        let slot = self
            .entries
            .get_mut(self.count)
            .ok_or(BtrfsError::Mkfs("too many leaf items"))?;
        write_bytes(
            &mut self.data,
            self.data_len,
            data,
            CopyContext {
                overflow: "leaf data size overflow",
                too_small: "leaf data exceeds capacity",
            },
        )?;
        *slot = LeafEntry {
            objectid,
            type_,
            offset,
            data_start: self.data_len,
            data_len: data.len(),
        };
        self.count = self
            .count
            .checked_add(1)
            .ok_or(BtrfsError::Mkfs("too many leaf items"))?;
        self.data_len = end;

        Ok(())
    }

    // Add a serializable structure payload to the leaf.
    pub(super) fn add_struct<T: AsBytes>(
        &mut self,
        objectid: u64,
        type_: u8,
        offset: u64,
        value: &T,
    ) -> Result<()> {
        let slot = self
            .entries
            .get_mut(self.count)
            .ok_or(BtrfsError::Mkfs("too many leaf items"))?;
        let start = self.data_len;
        let dest = self
            .data
            .get_mut(start..)
            .ok_or(BtrfsError::Mkfs("leaf data exceeds capacity"))?;
        let len = value
            .write_to(dest)
            .ok_or(BtrfsError::Mkfs("leaf data exceeds capacity"))?;
        *slot = LeafEntry {
            objectid,
            type_,
            offset,
            data_start: start,
            data_len: len,
        };
        self.count = self
            .count
            .checked_add(1)
            .ok_or(BtrfsError::Mkfs("too many leaf items"))?;
        self.data_len = start
            .checked_add(len)
            .ok_or(BtrfsError::Mkfs("leaf data size overflow"))?;

        Ok(())
    }

    // Write the sorted item headers and payloads into a node buffer.
    pub(super) fn write_into(&mut self, node: &mut [u8]) -> Result<()> {
        self.sort_entries();
        let item_size = size_of::<BtrfsItem>();
        let items_start = size_of::<BtrfsHeader>();
        let mut current_offset = BTRFS_DEFAULT_NODESIZE_USIZE
            .checked_sub(BTRFS_LEAF_DATA_OFFSET)
            .ok_or(BtrfsError::Mkfs("invalid leaf data offset"))?;

        for (index, entry) in self
            .entries
            .get(..self.count)
            .ok_or(BtrfsError::Mkfs("too many leaf items"))?
            .iter()
            .enumerate()
        {
            current_offset = current_offset
                .checked_sub(entry.data_len)
                .ok_or(BtrfsError::Mkfs("leaf data exceeds node size"))?;

            let mut item = BtrfsItem {
                key: BtrfsDiskKey {
                    objectid: [0; 8],
                    type_: 0,
                    offset: [0; 8],
                },
                offset: [0; 4],
                size: [0; 4],
            };
            write_disk_key(&mut item.key, entry.objectid, entry.type_, entry.offset);
            let item_offset = u32::try_from(current_offset)
                .map_err(|_error| BtrfsError::Mkfs("leaf item offset exceeds u32"))?;
            let item_len = u32::try_from(entry.data_len)
                .map_err(|_error| BtrfsError::Mkfs("leaf item size exceeds u32"))?;
            write_u32(&mut item.offset, item_offset);
            write_u32(&mut item.size, item_len);

            let header_start = index
                .checked_mul(item_size)
                .and_then(|offset| items_start.checked_add(offset))
                .ok_or(BtrfsError::Mkfs("leaf item offset overflow"))?;
            let mut item_bytes = [0_u8; size_of::<BtrfsItem>()];
            item.write_to(&mut item_bytes)
                .ok_or(BtrfsError::Mkfs("leaf item exceeds node size"))?;
            write_bytes(
                node,
                header_start,
                &item_bytes,
                CopyContext {
                    overflow: "leaf item offset overflow",
                    too_small: "leaf item exceeds node size",
                },
            )?;

            let data_start = BTRFS_LEAF_DATA_OFFSET
                .checked_add(current_offset)
                .ok_or(BtrfsError::Mkfs("leaf data offset overflow"))?;
            let source = byte_access::read::bytes(&self.data, entry.data_start, entry.data_len)
                .map_err(|_error| BtrfsError::Mkfs("leaf data range invalid"))?;
            write_bytes(
                node,
                data_start,
                source,
                CopyContext {
                    overflow: "leaf data offset overflow",
                    too_small: "leaf data exceeds node size",
                },
            )?;
        }

        Ok(())
    }

    fn sort_entries(&mut self) {
        let Some(entries) = self.entries.get_mut(..self.count) else {
            return;
        };
        entries.sort_unstable_by(|left, right| {
            left.objectid
                .cmp(&right.objectid)
                .then(left.type_.cmp(&right.type_))
                .then(left.offset.cmp(&right.offset))
        });
    }

    #[cfg(test)]
    #[cfg(feature = "std")]
    pub(super) fn prepare(&mut self) {
        self.sort_entries();
    }

    #[cfg(test)]
    #[cfg(feature = "std")]
    pub(super) fn key(&self, index: usize) -> Option<(u64, u8, u64)> {
        let entry = self.entries.get(index)?;

        Some((entry.objectid, entry.type_, entry.offset))
    }

    #[cfg(test)]
    #[cfg(feature = "std")]
    pub(super) fn payload(&self, index: usize) -> Option<&[u8]> {
        let entry = self.entries.get(index)?;
        let end = entry.data_start.checked_add(entry.data_len)?;

        self.data.get(entry.data_start..end)
    }

    #[cfg(test)]
    #[cfg(feature = "std")]
    pub(super) const fn payload_len(&self) -> usize {
        self.data_len
    }
}

impl Default for LeafBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[cfg(feature = "std")]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

    const LEAF_CAPACITY: u32 = 16_283; // BTRFS_DEFAULT_NODESIZE - BTRFS_LEAF_DATA_OFFSET

    fn build_node_slice(builder: &mut LeafBuilder) -> [u8; BTRFS_DEFAULT_NODESIZE_USIZE] {
        let mut node = [0_u8; BTRFS_DEFAULT_NODESIZE_USIZE];
        builder.write_into(&mut node).unwrap();

        node
    }

    fn header_at(node: &[u8], index: usize) -> (u64, u8, u64, u32, u32) {
        let start = 101_usize
            .checked_add(index.checked_mul(25).unwrap())
            .unwrap();
        let objectid = byte_access::read::u64_le(node, start).unwrap();
        let type_ = byte_access::read::byte(node, start.saturating_add(8)).unwrap();
        let offset = byte_access::read::u64_le(node, start.saturating_add(9)).unwrap();
        let data_offset = byte_access::read::u32_le(node, start.saturating_add(17)).unwrap();
        let size = byte_access::read::u32_le(node, start.saturating_add(21)).unwrap();

        (objectid, type_, offset, data_offset, size)
    }

    #[test]
    fn empty_leaf_builds_no_items() {
        // ARRANGE
        let mut builder = LeafBuilder::new();

        // ACT
        builder.prepare();

        // ASSERT
        assert_eq!(builder.item_count(), 0);
        assert_eq!(builder.payload_len(), 0);
    }

    #[test]
    fn single_item_places_data_at_leaf_tail() {
        // ARRANGE
        let mut builder = LeafBuilder::new();
        builder.add_item(7, 84, 9, &[1, 2, 3]).unwrap();

        // ACT
        let node = build_node_slice(&mut builder);

        // ASSERT
        let (objectid, type_, offset, data_offset, size) = header_at(&node, 0);
        assert_eq!((objectid, type_, offset), (7, 84, 9));
        assert_eq!(size, 3);
        assert_eq!(data_offset, LEAF_CAPACITY - 3);
        assert_eq!(node.get(0x3FFD..0x4000), Some([1, 2, 3].as_slice()));
    }

    #[test]
    fn items_are_sorted_by_objectid_type_offset() {
        // ARRANGE
        let mut builder = LeafBuilder::new();
        builder.add_item(9, 1, 0, &[1]).unwrap();
        builder.add_item(1, 1, 0, &[2]).unwrap();
        builder.add_item(5, 84, 7, &[3]).unwrap();
        builder.add_item(5, 12, 9, &[4]).unwrap();
        builder.add_item(5, 84, 3, &[5]).unwrap();

        // ACT
        builder.prepare();

        // ASSERT
        let keys: Vec<_> = (0..builder.item_count())
            .map(|index| builder.key(index).unwrap())
            .collect();
        assert_eq!(
            keys,
            vec![(1, 1, 0), (5, 12, 9), (5, 84, 3), (5, 84, 7), (9, 1, 0)]
        );
    }

    #[test]
    fn data_chunks_are_stacked_from_leaf_tail_backwards() {
        // ARRANGE
        let mut builder = LeafBuilder::new();
        builder.add_item(1, 1, 0, &[0xAA]).unwrap();
        builder.add_item(2, 1, 0, &[0xBB, 0xCC]).unwrap();

        // ACT
        let node = build_node_slice(&mut builder);

        // ASSERT
        let (_, _, _, first_offset, _) = header_at(&node, 0);
        let (_, _, _, second_offset, _) = header_at(&node, 1);
        assert_eq!(first_offset, LEAF_CAPACITY - 1);
        assert_eq!(second_offset, LEAF_CAPACITY - 3);
        assert_eq!(
            node.get(0x3FFD..0x4000),
            Some([0xBB, 0xCC, 0xAA].as_slice())
        );
    }

    #[test]
    fn build_rejects_data_larger_than_leaf_capacity() {
        // ARRANGE
        let mut builder = LeafBuilder::new();
        let payload = vec![0_u8; 16_300];

        // ACT
        let result = builder.add_item(1, 1, 0, &payload);

        // ASSERT
        assert!(matches!(result, Err(BtrfsError::Mkfs(_))));
    }

    #[test]
    fn add_item_rejects_more_than_max_items() {
        // ARRANGE
        let mut builder = LeafBuilder::new();
        for _ in 0..MAX_ITEMS {
            builder.add_item(1, 1, 0, &[1]).unwrap();
        }

        // ACT
        let result = builder.add_item(1, 1, 0, &[1]);

        // ASSERT
        assert!(matches!(result, Err(BtrfsError::Mkfs(_))));
    }

    #[test]
    fn add_struct_serializes_payload_into_leaf() {
        // ARRANGE
        let mut builder = LeafBuilder::new();
        let mut value = BtrfsDiskKey {
            objectid: [0; 8],
            type_: 0,
            offset: [0; 8],
        };
        write_disk_key(&mut value, 7, 84, 9);

        // ACT
        builder.add_struct(1, 2, 3, &value).unwrap();
        let node = build_node_slice(&mut builder);

        // ASSERT
        let (_, _, _, data_offset, size) = header_at(&node, 0);
        assert_eq!(size, 17);
        let mut expected = [0_u8; 17];
        expected[0..8].copy_from_slice(&7_u64.to_le_bytes());
        expected[8] = 84;
        expected[9..17].copy_from_slice(&9_u64.to_le_bytes());
        let start = 101_usize
            .checked_add(usize::try_from(data_offset).unwrap())
            .unwrap();
        assert_eq!(
            node.get(start..start.checked_add(17).unwrap()),
            Some(expected.as_slice())
        );
    }
}
