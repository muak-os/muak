//! Btrfs filesystem creation orchestration.
//!
//! This module provides the main `MkfsContext` that coordinates the creation
//! of all btrfs trees and the superblock.

use core::mem::size_of;

use super::accessors::{write_disk_key, write_u16, write_u32, write_u64, write_uuid};
use super::checksum::compute_checksum;
use super::chunk::{BTRFS_BLOCK_GROUP_SYSTEM, ChunkBuilder};
use super::layout::{
    BTRFS_DEFAULT_NODESIZE, BTRFS_DEFAULT_NODESIZE_USIZE, BTRFS_DEFAULT_SECTORSIZE,
    BTRFS_DEFAULT_SECTORSIZE_U64, BTRFS_DEFAULT_SECTORSIZE_USIZE, BTRFS_FIRST_CHUNK_TREE_OBJECTID,
    BTRFS_MKFS_RESERVED_SIZE, BTRFS_MKFS_SYSTEM_DUP_SIZE, DiskLayout,
};
use super::node::LeafBuilder;
use super::structures::{
    AsBytes as _, BTRFS_CSUM_SIZE, BTRFS_LABEL_SIZE, BTRFS_SUPER_INFO_SIZE, BTRFS_UUID_SIZE,
    BtrfsDevItem, BtrfsDiskKey, BtrfsHeader, BtrfsSuperBlock,
};
use super::trees::{
    BTRFS_CHUNK_ITEM_KEY, BTRFS_ROOT_TREE_DIR_OBJECTID, BlockGroupTreeBuilder, ChunkTreeBuilder,
    CsumTreeBuilder, DataRelocTreeBuilder, DevTreeBuilder, ExtentTreeBuilder, FreeSpaceTreeBuilder,
    FsTreeBuilder, RootTreeBuilder, TreeBuilder, TreeContext, UuidTreeBuilder,
};
use super::{FormatConfig, WriteAt};
use crate::error::{BtrfsError, Result};

// Final Btrfs filesystem magic value.
const BTRFS_MAGIC: u64 = 0x4D5F_5366_5248_425F;

// Temporary Btrfs filesystem magic written before mirrors are finalized.
const BTRFS_MAGIC_TEMPORARY: u64 = 0x4D5F_5366_5248_4221;

// Primary superblock offset.
const BTRFS_SUPER_INFO_OFFSET: u64 = 0x0001_0000;

// Serialized superblock size as a 64-bit byte count.
const BTRFS_SUPER_INFO_SIZE_U64: u64 = 4096;

// Number of superblock mirror locations to consider.
const BTRFS_SUPER_MIRROR_MAX: u32 = 3;

// Static zero block used to clear the reserved area before formatting.
static ZERO_BLOCK: [u8; BTRFS_DEFAULT_SECTORSIZE_USIZE] = [0; BTRFS_DEFAULT_SECTORSIZE_USIZE];

// Default incompatible feature set written by mkfs.
const BTRFS_FEATURE_INCOMPAT_DEFAULT: u64 = BTRFS_FEATURE_INCOMPAT_MIXED_BACKREF
    | BTRFS_FEATURE_INCOMPAT_BIG_METADATA
    | BTRFS_FEATURE_INCOMPAT_EXTENDED_IREF
    | BTRFS_FEATURE_INCOMPAT_SKINNY_METADATA
    | BTRFS_FEATURE_INCOMPAT_NO_HOLES;

// Mixed backref incompatible feature flag.
const BTRFS_FEATURE_INCOMPAT_MIXED_BACKREF: u64 = 1 << 0;

// Big metadata incompatible feature flag.
const BTRFS_FEATURE_INCOMPAT_BIG_METADATA: u64 = 1 << 5;

// Extended inode reference incompatible feature flag.
const BTRFS_FEATURE_INCOMPAT_EXTENDED_IREF: u64 = 1 << 6;

// Skinny metadata incompatible feature flag.
const BTRFS_FEATURE_INCOMPAT_SKINNY_METADATA: u64 = 1 << 8;

// No-holes incompatible feature flag.
const BTRFS_FEATURE_INCOMPAT_NO_HOLES: u64 = 1 << 9;

// Default read-only-compatible feature set written by mkfs.
const BTRFS_FEATURE_COMPAT_RO_DEFAULT: u64 = BTRFS_FEATURE_COMPAT_RO_FREE_SPACE_TREE
    | BTRFS_FEATURE_COMPAT_RO_FREE_SPACE_TREE_VALID
    | BTRFS_FEATURE_COMPAT_RO_BLOCK_GROUP_TREE;

// Free-space tree read-only-compatible feature flag.
const BTRFS_FEATURE_COMPAT_RO_FREE_SPACE_TREE: u64 = 1 << 0;

// Valid free-space tree read-only-compatible feature flag.
const BTRFS_FEATURE_COMPAT_RO_FREE_SPACE_TREE_VALID: u64 = 1 << 1;

// Block-group tree read-only-compatible feature flag.
const BTRFS_FEATURE_COMPAT_RO_BLOCK_GROUP_TREE: u64 = 1 << 3;

// CRC32C checksum type value.
const BTRFS_CSUM_TYPE_CRC32: u16 = 0;

// Tree header written flag.
const BTRFS_HEADER_FLAG_WRITTEN: u64 = 1 << 0;

// Shift for the backref revision in tree header flags.
const BTRFS_BACKREF_REV_SHIFT: u64 = 56;

// Mixed backref revision value stored in tree header flags.
const BTRFS_MIXED_BACKREF_REV: u64 = 1;

// Superblock written flag.
const BTRFS_SUPER_FLAG_WRITTEN: u64 = 1 << 0;

// Context for creating a btrfs filesystem.
//
// This struct orchestrates the creation of all btrfs structures
// but delegates the actual tree building to specialized builders.
pub(super) struct MkfsContext<'a, 'b, W: WriteAt> {
    device: &'a mut W,
    device_size: u64,
    label: &'b str,
    fsid: [u8; BTRFS_UUID_SIZE],
    chunk_uuid: [u8; BTRFS_UUID_SIZE],
    dev_uuid: [u8; BTRFS_UUID_SIZE],
    fs_uuid: [u8; BTRFS_UUID_SIZE],
    generation: u64,
    timestamp: u64,
    layout: DiskLayout,
}

impl<'a, 'b, W: WriteAt> MkfsContext<'a, 'b, W> {
    // Create a new mkfs context.
    //
    // # Arguments
    // * `device` - The device target to write to
    // * `device_size` - Size of the device in bytes
    // * `label` - Filesystem label
    // * `config` - Filesystem identity and timestamp configuration
    #[must_use = "dropping it discards the opened mkfs context"]
    pub(super) fn new(
        device: &'a mut W,
        device_size: u64,
        label: &'b str,
        config: &FormatConfig<'_>,
    ) -> Self {
        let device_size = device_size
            .checked_div(BTRFS_DEFAULT_SECTORSIZE_U64)
            .unwrap_or(0)
            .saturating_mul(BTRFS_DEFAULT_SECTORSIZE_U64);
        let layout = DiskLayout::new(device_size);
        Self {
            device,
            device_size,
            label,
            fsid: config.fsid,
            chunk_uuid: config.chunk_uuid,
            dev_uuid: config.dev_uuid,
            fs_uuid: config.fs_uuid,
            generation: 1,
            timestamp: config.timestamp,
            layout,
        }
    }

    // Build a leaf node with header and checksum.
    fn build_node(
        &self,
        leaf: &mut LeafBuilder,
        offset: u64,
        owner: u64,
        node: &mut [u8; BTRFS_DEFAULT_NODESIZE_USIZE],
    ) -> Result<()> {
        node.fill(0);

        let mut header = BtrfsHeader::new();
        write_u64(&mut header.bytenr, offset);
        write_u64(
            &mut header.flags,
            BTRFS_HEADER_FLAG_WRITTEN | (BTRFS_MIXED_BACKREF_REV << BTRFS_BACKREF_REV_SHIFT),
        );
        write_uuid(&mut header.chunk_tree_uuid, &self.chunk_uuid);
        write_u64(&mut header.generation, self.generation);
        write_u64(&mut header.owner, owner);
        let item_count = u32::try_from(leaf.item_count())
            .map_err(|_error| BtrfsError::Mkfs("too many leaf items"))?;
        write_u32(&mut header.nritems, item_count);
        header.level = 0;
        write_uuid(&mut header.fsid, &self.fsid);

        let header_len = header
            .write_to(node)
            .ok_or(BtrfsError::Mkfs("header exceeds node buffer"))?;
        if header_len != size_of::<BtrfsHeader>() {
            return Err(BtrfsError::Mkfs("invalid header size"));
        }

        leaf.write_into(node)?;

        let checksum_input = node
            .get(BTRFS_CSUM_SIZE..)
            .ok_or_else(invalid_checksum_range)?;
        let csum = compute_checksum(checksum_input);
        copy_into(node, 0, &csum)?;

        Ok(())
    }

    // Write a leaf to the metadata DUP chunk (both stripes).
    fn write_meta_leaf(&mut self, logical: u64, owner: u64, leaf: &mut LeafBuilder) -> Result<()> {
        let mut node = [0_u8; BTRFS_DEFAULT_NODESIZE_USIZE];
        self.build_node(leaf, logical, owner, &mut node)?;
        let phys_0 = self.layout.meta_logical_to_phys(logical);
        let phys_1 = phys_0.saturating_add(self.layout.meta_stripe_size());
        self.device.write_at(phys_0, &node)?;
        self.device.write_at(phys_1, &node)?;
        Ok(())
    }

    // Create the chunk tree and write the system chunk data into `sys_chunk_out`.
    fn make_chunk_tree(&mut self, sys_chunk_out: &mut [u8]) -> Result<usize> {
        let builder = ChunkTreeBuilder::new();
        let mut leaf = LeafBuilder::new();
        let tree_ref = {
            let ctx = self.create_context();
            builder.build(&ctx, &mut leaf)?
        };

        // Write to system chunk
        let mut node = [0_u8; BTRFS_DEFAULT_NODESIZE_USIZE];
        self.build_node(
            &mut leaf,
            tree_ref.logical_offset,
            tree_ref.owner,
            &mut node,
        )?;
        let phys_0 = self.layout.sys_logical_to_phys(tree_ref.logical_offset);
        let phys_1 = phys_0.saturating_add(BTRFS_MKFS_SYSTEM_DUP_SIZE);
        self.device.write_at(phys_0, &node)?;
        self.device.write_at(phys_1, &node)?;

        let sys_chunk = ChunkBuilder::dup(
            BTRFS_MKFS_SYSTEM_DUP_SIZE,
            BTRFS_BLOCK_GROUP_SYSTEM,
            self.layout.sys_phys_0(),
            self.layout.sys_phys_1(),
        );
        sys_chunk.build_into(&self.dev_uuid, sys_chunk_out)
    }

    // Create a tree context.
    const fn create_context(&self) -> TreeContext<'_> {
        TreeContext::new(
            &self.layout,
            &self.fsid,
            &self.chunk_uuid,
            &self.dev_uuid,
            &self.fs_uuid,
            self.generation,
            self.device_size,
        )
    }

    // Build and write a tree using the provided builder.
    fn build_and_write_tree<T: TreeBuilder>(&mut self, builder: &T) -> Result<()> {
        let mut leaf = LeafBuilder::new();
        let tree_ref = {
            let ctx = self.create_context();
            builder.build(&ctx, &mut leaf)?
        };
        self.write_meta_leaf(tree_ref.logical_offset, tree_ref.owner, &mut leaf)
    }

    // Create all metadata trees.
    fn make_trees(&mut self, now: u64) -> Result<()> {
        self.build_and_write_tree(&DevTreeBuilder::new())?;
        self.build_and_write_tree(&ExtentTreeBuilder::new())?;
        self.build_and_write_tree(&BlockGroupTreeBuilder::new())?;
        self.build_and_write_tree(&FreeSpaceTreeBuilder::new())?;
        self.build_and_write_tree(&FsTreeBuilder::new(now))?;
        self.build_and_write_tree(&DataRelocTreeBuilder::new(now))?;
        self.build_and_write_tree(&UuidTreeBuilder::new())?;
        self.build_and_write_tree(&CsumTreeBuilder::new())?;
        self.build_and_write_tree(&RootTreeBuilder::new(now))?;

        Ok(())
    }

    // Write the superblock to the device.
    fn write_superblock(&mut self, sb: &mut BtrfsSuperBlock, bytenr: u64) -> Result<()> {
        write_u64(&mut sb.bytenr, bytenr);

        let mut buf = [0_u8; BTRFS_SUPER_INFO_SIZE];
        let len = sb
            .write_to(&mut buf)
            .ok_or(BtrfsError::Mkfs("superblock exceeds buffer"))?;
        if len != BTRFS_SUPER_INFO_SIZE {
            return Err(BtrfsError::Mkfs("invalid superblock size"));
        }
        let checksum_input = buf
            .get(BTRFS_CSUM_SIZE..len)
            .ok_or_else(invalid_superblock_checksum_range)?;
        let csum = compute_checksum(checksum_input);
        copy_into(&mut buf, 0, &csum)?;

        self.device.write_at(bytenr, &buf)?;
        Ok(())
    }

    // Write superblock mirrors.
    fn write_superblock_mirrors(&mut self, sb: &mut BtrfsSuperBlock) -> Result<()> {
        let device_size = self.device_size;
        let mirrors = (0..BTRFS_SUPER_MIRROR_MAX).take_while(|&mirror| {
            btrfs_sb_offset(mirror).saturating_add(BTRFS_SUPER_INFO_SIZE_U64) <= device_size
        });
        for mirror in mirrors {
            self.write_superblock(sb, btrfs_sb_offset(mirror))?;
        }
        Ok(())
    }

    // Create and write the superblock.
    fn make_superblock(&mut self, sys_chunk_data: &[u8]) -> Result<()> {
        let mut sb = BtrfsSuperBlock::new();

        write_u64(&mut sb.flags, BTRFS_SUPER_FLAG_WRITTEN);
        write_u64(&mut sb.magic, BTRFS_MAGIC_TEMPORARY);
        write_u64(&mut sb.generation, self.generation);
        write_u64(
            &mut sb.root,
            self.layout.meta_block(super::layout::BLK_ROOT),
        );
        write_u64(&mut sb.chunk_root, self.layout.chunk_tree_logical());
        write_u64(&mut sb.total_bytes, self.device_size);
        write_u64(&mut sb.bytes_used, DiskLayout::total_bytes_used());
        write_u64(&mut sb.root_dir_objectid, BTRFS_ROOT_TREE_DIR_OBJECTID);
        write_u64(&mut sb.num_devices, 1);
        write_u32(&mut sb.sectorsize, BTRFS_DEFAULT_SECTORSIZE);
        write_u32(&mut sb.nodesize, BTRFS_DEFAULT_NODESIZE);
        write_u32(&mut sb.leafsize, BTRFS_DEFAULT_NODESIZE);
        write_u32(&mut sb.stripesize, BTRFS_DEFAULT_SECTORSIZE);
        write_u64(&mut sb.chunk_root_generation, self.generation);
        write_u64(&mut sb.compat_ro_flags, BTRFS_FEATURE_COMPAT_RO_DEFAULT);
        write_u64(&mut sb.incompat_flags, BTRFS_FEATURE_INCOMPAT_DEFAULT);
        write_u16(&mut sb.csum_type, BTRFS_CSUM_TYPE_CRC32);

        write_uuid(&mut sb.fsid, &self.fsid);

        // Dev item
        let mut dev = BtrfsDevItem::new();
        write_u64(&mut dev.devid, 1);
        write_u64(&mut dev.total_bytes, self.device_size);
        write_u64(&mut dev.bytes_used, self.layout.dev_bytes_used());
        write_u32(&mut dev.io_align, BTRFS_DEFAULT_SECTORSIZE);
        write_u32(&mut dev.io_width, BTRFS_DEFAULT_SECTORSIZE);
        write_u32(&mut dev.sector_size, BTRFS_DEFAULT_SECTORSIZE);
        write_uuid(&mut dev.uuid, &self.dev_uuid);
        write_uuid(&mut dev.fsid, &self.fsid);
        sb.dev_item = dev;

        // Label
        let label_bytes = self.label.as_bytes();
        let len = label_bytes.len().min(BTRFS_LABEL_SIZE.saturating_sub(1));
        let label = label_bytes
            .get(..len)
            .ok_or(BtrfsError::Mkfs("invalid label range"))?;
        copy_into(&mut sb.label, 0, label)?;

        // sys_chunk_array: key + DUP system chunk data
        let mut key = BtrfsDiskKey {
            objectid: [0; 8],
            type_: 0,
            offset: [0; 8],
        };
        write_disk_key(
            &mut key,
            BTRFS_FIRST_CHUNK_TREE_OBJECTID,
            BTRFS_CHUNK_ITEM_KEY,
            self.layout.sys_logical(),
        );
        let mut key_bytes = [0_u8; size_of::<BtrfsDiskKey>()];
        let key_len = key
            .write_to(&mut key_bytes)
            .ok_or(BtrfsError::Mkfs("disk key exceeds buffer"))?;
        copy_into(&mut sb.sys_chunk_array, 0, &key_bytes)?;
        let sys_chunk_array_size = key_len
            .checked_add(sys_chunk_data.len())
            .ok_or(BtrfsError::Mkfs("system chunk array size overflow"))?;
        copy_into(&mut sb.sys_chunk_array, key_len, sys_chunk_data)?;
        let sys_chunk_array_size = u32::try_from(sys_chunk_array_size)
            .map_err(|_error| BtrfsError::Mkfs("system chunk array is too large"))?;
        write_u32(&mut sb.sys_chunk_array_size, sys_chunk_array_size);

        self.write_superblock(&mut sb, BTRFS_SUPER_INFO_OFFSET)?;

        write_u64(&mut sb.magic, BTRFS_MAGIC);
        self.write_superblock_mirrors(&mut sb)?;

        Ok(())
    }

    // Create the btrfs filesystem.
    //
    // # Errors
    // Returns an error if the device is too small or any filesystem write fails.
    pub(super) fn make_btrfs(&mut self) -> Result<()> {
        let min_size = self.layout.min_device_size();
        if self.device_size < min_size {
            return Err(BtrfsError::DeviceTooSmall {
                min_size,
                actual_size: self.device_size,
            });
        }

        let mut offset = 0_u64;
        while offset < BTRFS_MKFS_RESERVED_SIZE {
            self.device.write_at(offset, &ZERO_BLOCK)?;
            offset = offset.saturating_add(BTRFS_DEFAULT_SECTORSIZE_U64);
        }

        let now = self.timestamp;
        let mut sys_chunk = [0_u8; ChunkBuilder::MAX_BYTES];
        let sys_chunk_len = self.make_chunk_tree(&mut sys_chunk)?;

        self.make_trees(now)?;
        let sys_chunk_data = sys_chunk
            .get(..sys_chunk_len)
            .ok_or(BtrfsError::Mkfs("system chunk exceeds buffer"))?;
        self.make_superblock(sys_chunk_data)?;

        Ok(())
    }
}

// Superblock mirror offset for the requested mirror index.
const fn btrfs_sb_offset(mirror: u32) -> u64 {
    match mirror {
        0 => BTRFS_SUPER_INFO_OFFSET,
        1 => 0x0400_0000,
        _ => 0x0040_0000_0000,
    }
}

fn copy_into(dest: &mut [u8], offset: usize, src: &[u8]) -> Result<()> {
    let end = offset
        .checked_add(src.len())
        .ok_or(BtrfsError::Mkfs("copy offset overflow"))?;
    let dest = dest
        .get_mut(offset..end)
        .ok_or(BtrfsError::Mkfs("copy exceeds destination buffer"))?;
    dest.copy_from_slice(src);
    Ok(())
}

const fn invalid_checksum_range() -> BtrfsError {
    BtrfsError::Mkfs("invalid checksum range")
}

const fn invalid_superblock_checksum_range() -> BtrfsError {
    BtrfsError::Mkfs("invalid superblock checksum range")
}

#[cfg(test)]
#[cfg(feature = "std")]
mod tests {
    use std::fs::{File, OpenOptions};

    use super::super::node::LeafBuilder;
    use super::*;

    const DEVICE_5G: u64 = 5_368_709_120;

    fn dev_null() -> File {
        OpenOptions::new().write(true).open("/dev/null").unwrap()
    }

    const fn config(label: &str) -> FormatConfig<'_> {
        FormatConfig {
            label,
            fsid: [1; BTRFS_UUID_SIZE],
            chunk_uuid: [2; BTRFS_UUID_SIZE],
            dev_uuid: [3; BTRFS_UUID_SIZE],
            fs_uuid: [4; BTRFS_UUID_SIZE],
            timestamp: 42,
        }
    }

    #[test]
    fn superblock_offsets_match_mirror_positions() {
        // ASSERT
        assert_eq!(btrfs_sb_offset(0), 0x0001_0000);
        assert_eq!(btrfs_sb_offset(1), 0x0400_0000);
        assert_eq!(btrfs_sb_offset(2), 0x0040_0000_0000);
        assert_eq!(btrfs_sb_offset(9), 0x0040_0000_0000);
    }

    #[test]
    fn copy_into_writes_source_at_offset() {
        // ARRANGE
        let mut dest = [0_u8; 8];
        let src = [1_u8, 2, 3];

        // ACT
        let result = copy_into(&mut dest, 2, &src);

        // ASSERT
        assert!(matches!(result, Ok(())));
        assert_eq!(dest, [0, 0, 1, 2, 3, 0, 0, 0]);
    }

    #[test]
    fn copy_into_rejects_overflowing_offset() {
        // ARRANGE
        let mut dest = [0_u8; 8];

        // ACT
        let result = copy_into(&mut dest, usize::MAX, &[1]);

        // ASSERT
        assert!(matches!(result, Err(BtrfsError::Mkfs(_))));
    }

    #[test]
    fn copy_into_rejects_destination_overrun() {
        // ARRANGE
        let mut dest = [0_u8; 4];

        // ACT
        let result = copy_into(&mut dest, 2, &[1, 2, 3]);

        // ASSERT
        assert!(matches!(result, Err(BtrfsError::Mkfs(_))));
    }

    #[test]
    fn build_node_places_header_items_data_and_checksum() {
        // ARRANGE
        let mut file = dev_null();
        let cfg = config("test");
        let context = MkfsContext::new(&mut file, DEVICE_5G, cfg.label, &cfg);
        let mut leaf = LeafBuilder::new();
        leaf.add_item(1, 84, 0, &[0xAB; 4]).unwrap();
        let mut node = [0_u8; BTRFS_DEFAULT_NODESIZE_USIZE];

        // ACT
        context
            .build_node(&mut leaf, 123_456, 5, &mut node)
            .unwrap();

        // ASSERT
        assert_eq!(node.len(), 0x4000);
        assert_eq!(
            u64::from_le_bytes(node[48..56].try_into().unwrap()),
            123_456
        );
        assert_eq!(
            u64::from_le_bytes(node[56..64].try_into().unwrap()),
            0x0100_0000_0000_0001
        );
        assert_eq!(node.get(32..48), Some(context.fsid.as_slice()));
        assert_eq!(node.get(64..80), Some(context.chunk_uuid.as_slice()));
        assert_eq!(u64::from_le_bytes(node[80..88].try_into().unwrap()), 1);
        assert_eq!(u64::from_le_bytes(node[88..96].try_into().unwrap()), 5);
        assert_eq!(u32::from_le_bytes(node[96..100].try_into().unwrap()), 1);
        assert_eq!(node.get(100), Some(&0));
        assert_eq!(u64::from_le_bytes(node[101..109].try_into().unwrap()), 1);
        assert_eq!(node.get(109), Some(&84));
        assert_eq!(node.get(16_380..0x4000), Some([0xAB; 4].as_slice()));
        assert_eq!(
            node.get(0..4),
            Some(compute_checksum(&node[32..]).as_slice())
        );
    }

    #[test]
    fn make_btrfs_writes_filesystem_to_device() {
        // ARRANGE
        let mut file = dev_null();
        let cfg = config("test");
        let mut context = MkfsContext::new(&mut file, DEVICE_5G, cfg.label, &cfg);

        // ACT
        let result = context.make_btrfs();

        // ASSERT
        assert!(matches!(result, Ok(())), "make_btrfs failed: {result:?}");
    }

    #[test]
    fn make_btrfs_truncates_overlong_labels() {
        // ARRANGE
        let label = "x".repeat(300);
        let mut file = dev_null();
        let cfg = config(&label);
        let mut context = MkfsContext::new(&mut file, DEVICE_5G, cfg.label, &cfg);

        // ACT
        let result = context.make_btrfs();

        // ASSERT
        assert!(matches!(result, Ok(())), "make_btrfs failed: {result:?}");
    }

    #[test]
    fn make_btrfs_rejects_devices_below_minimum_size() {
        // ARRANGE
        let mut file = dev_null();
        let cfg = config("small");
        let mut context = MkfsContext::new(&mut file, 0x0010_0000, cfg.label, &cfg);

        // ACT
        let result = context.make_btrfs();

        // ASSERT
        assert!(matches!(result, Err(BtrfsError::DeviceTooSmall { .. })));
    }
}
