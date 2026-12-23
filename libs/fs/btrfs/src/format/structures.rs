macro_rules! impl_as_bytes {
    ($type:ty { $($field:ident),+ $(,)? }) => {
        impl AsBytes for $type {
            fn write_to(&self, dest: &mut [u8]) -> Option<usize> {
                let mut offset = 0_usize;
                $(
                    let value = self.$field;
                    let written = value.write_to(dest.get_mut(offset..)?)?;
                    offset = offset.checked_add(written)?;
                )+

                Some(offset)
            }
        }
    };
}

// Bytes reserved for a checksum in Btrfs headers.
pub(super) const BTRFS_CSUM_SIZE: usize = 32;

// Maximum bytes stored for the filesystem label.
pub(super) const BTRFS_LABEL_SIZE: usize = 256;

// Bytes stored for a UUID on disk.
pub(super) const BTRFS_UUID_SIZE: usize = 16;

// Bytes stored for a filesystem UUID on disk.
const BTRFS_FSID_SIZE: usize = 16;

// Serialized size of a Btrfs superblock.
pub(super) const BTRFS_SUPER_INFO_SIZE: usize = 4096;

// Bytes reserved for the superblock system chunk array.
const BTRFS_SYSTEM_CHUNK_ARRAY_SIZE: usize = 2048;

// Safe byte serialization for on-disk structures.
pub(super) trait AsBytes {
    fn write_to(&self, dest: &mut [u8]) -> Option<usize>;
}

impl AsBytes for u8 {
    fn write_to(&self, dest: &mut [u8]) -> Option<usize> {
        *dest.first_mut()? = *self;

        Some(1)
    }
}

impl<T: AsBytes, const N: usize> AsBytes for [T; N] {
    fn write_to(&self, dest: &mut [u8]) -> Option<usize> {
        let mut offset = 0_usize;
        for item in self {
            let written = item.write_to(dest.get_mut(offset..)?)?;
            offset = offset.checked_add(written)?;
        }

        Some(offset)
    }
}

// Disk key for btrfs items.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsDiskKey {
    pub objectid: [u8; 8],
    pub type_: u8,
    pub offset: [u8; 8],
}

impl_as_bytes!(BtrfsDiskKey {
    objectid,
    type_,
    offset,
});

// Btrfs item header in leaf nodes.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsItem {
    pub key: BtrfsDiskKey,
    pub offset: [u8; 4],
    pub size: [u8; 4],
}

impl_as_bytes!(BtrfsItem { key, offset, size });

// Common header for all tree nodes.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsHeader {
    pub csum: [u8; BTRFS_CSUM_SIZE],
    pub fsid: [u8; BTRFS_FSID_SIZE],
    pub bytenr: [u8; 8],
    pub flags: [u8; 8],
    pub chunk_tree_uuid: [u8; BTRFS_UUID_SIZE],
    pub generation: [u8; 8],
    pub owner: [u8; 8],
    pub nritems: [u8; 4],
    pub level: u8,
}

impl_as_bytes!(BtrfsHeader {
    csum,
    fsid,
    bytenr,
    flags,
    chunk_tree_uuid,
    generation,
    owner,
    nritems,
    level,
});

impl BtrfsHeader {
    #[must_use = "dropping it discards the initialised header"]
    pub(super) const fn new() -> Self {
        Self {
            csum: [0; BTRFS_CSUM_SIZE],
            fsid: [0; BTRFS_FSID_SIZE],
            bytenr: [0; 8],
            flags: [0; 8],
            chunk_tree_uuid: [0; BTRFS_UUID_SIZE],
            generation: [0; 8],
            owner: [0; 8],
            nritems: [0; 4],
            level: 0,
        }
    }
}

impl Default for BtrfsHeader {
    fn default() -> Self {
        Self::new()
    }
}

// Device item.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsDevItem {
    pub devid: [u8; 8],
    pub total_bytes: [u8; 8],
    pub bytes_used: [u8; 8],
    pub io_align: [u8; 4],
    pub io_width: [u8; 4],
    pub sector_size: [u8; 4],
    pub type_: [u8; 8],
    pub generation: [u8; 8],
    pub start_offset: [u8; 8],
    pub dev_group: [u8; 4],
    pub seek_speed: u8,
    pub bandwidth: u8,
    pub uuid: [u8; BTRFS_UUID_SIZE],
    pub fsid: [u8; BTRFS_FSID_SIZE],
}

impl_as_bytes!(BtrfsDevItem {
    devid,
    total_bytes,
    bytes_used,
    io_align,
    io_width,
    sector_size,
    type_,
    generation,
    start_offset,
    dev_group,
    seek_speed,
    bandwidth,
    uuid,
    fsid,
});

impl BtrfsDevItem {
    #[must_use = "dropping it discards the initialised dev item"]
    pub(super) const fn new() -> Self {
        Self {
            devid: [0; 8],
            total_bytes: [0; 8],
            bytes_used: [0; 8],
            io_align: [0; 4],
            io_width: [0; 4],
            sector_size: [0; 4],
            type_: [0; 8],
            generation: [0; 8],
            start_offset: [0; 8],
            dev_group: [0; 4],
            seek_speed: 0,
            bandwidth: 0,
            uuid: [0; BTRFS_UUID_SIZE],
            fsid: [0; BTRFS_FSID_SIZE],
        }
    }
}

impl Default for BtrfsDevItem {
    fn default() -> Self {
        Self::new()
    }
}

// Stripe within a chunk.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsStripe {
    pub devid: [u8; 8],
    pub offset: [u8; 8],
    pub dev_uuid: [u8; BTRFS_UUID_SIZE],
}

impl_as_bytes!(BtrfsStripe {
    devid,
    offset,
    dev_uuid,
});

// Chunk item.
#[repr(C, packed)]
#[derive(Debug)]
pub(super) struct BtrfsChunk {
    pub length: [u8; 8],
    pub owner: [u8; 8],
    pub stripe_len: [u8; 8],
    pub type_: [u8; 8],
    pub io_align: [u8; 4],
    pub io_width: [u8; 4],
    pub sector_size: [u8; 4],
    pub num_stripes: [u8; 2],
    pub sub_stripes: [u8; 2],
}

impl_as_bytes!(BtrfsChunk {
    length,
    owner,
    stripe_len,
    type_,
    io_align,
    io_width,
    sector_size,
    num_stripes,
    sub_stripes,
});

// Block group item.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsBlockGroupItem {
    pub used: [u8; 8],
    pub chunk_objectid: [u8; 8],
    pub flags: [u8; 8],
}

impl_as_bytes!(BtrfsBlockGroupItem {
    used,
    chunk_objectid,
    flags,
});

// Timespec.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsTimespec {
    pub sec: [u8; 8],
    pub nsec: [u8; 4],
}

impl_as_bytes!(BtrfsTimespec { sec, nsec });

// Inode item.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsInodeItem {
    pub generation: [u8; 8],
    pub transid: [u8; 8],
    pub size: [u8; 8],
    pub nbytes: [u8; 8],
    pub block_group: [u8; 8],
    pub nlink: [u8; 4],
    pub uid: [u8; 4],
    pub gid: [u8; 4],
    pub mode: [u8; 4],
    pub rdev: [u8; 8],
    pub flags: [u8; 8],
    pub sequence: [u8; 8],
    pub reserved: [u8; 32],
    pub atime: BtrfsTimespec,
    pub ctime: BtrfsTimespec,
    pub mtime: BtrfsTimespec,
    pub otime: BtrfsTimespec,
}

impl_as_bytes!(BtrfsInodeItem {
    generation,
    transid,
    size,
    nbytes,
    block_group,
    nlink,
    uid,
    gid,
    mode,
    rdev,
    flags,
    sequence,
    reserved,
    atime,
    ctime,
    mtime,
    otime,
});

// Root item.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsRootItem {
    pub inode: BtrfsInodeItem,
    pub generation: [u8; 8],
    pub root_dirid: [u8; 8],
    pub bytenr: [u8; 8],
    pub byte_limit: [u8; 8],
    pub bytes_used: [u8; 8],
    pub last_snapshot: [u8; 8],
    pub flags: [u8; 8],
    pub refs: [u8; 4],
    pub drop_progress: BtrfsDiskKey,
    pub drop_level: u8,
    pub level: u8,
    pub generation_v2: [u8; 8],
    pub uuid: [u8; BTRFS_UUID_SIZE],
    pub parent_uuid: [u8; BTRFS_UUID_SIZE],
    pub received_uuid: [u8; BTRFS_UUID_SIZE],
    pub ctransid: [u8; 8],
    pub otransid: [u8; 8],
    pub stransid: [u8; 8],
    pub rtransid: [u8; 8],
    pub ctime: BtrfsTimespec,
    pub otime: BtrfsTimespec,
    pub stime: BtrfsTimespec,
    pub rtime: BtrfsTimespec,
    pub reserved: [u8; 64],
}

impl_as_bytes!(BtrfsRootItem {
    inode,
    generation,
    root_dirid,
    bytenr,
    byte_limit,
    bytes_used,
    last_snapshot,
    flags,
    refs,
    drop_progress,
    drop_level,
    level,
    generation_v2,
    uuid,
    parent_uuid,
    received_uuid,
    ctransid,
    otransid,
    stransid,
    rtransid,
    ctime,
    otime,
    stime,
    rtime,
    reserved,
});

// Inode reference.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsInodeRef {
    pub index: [u8; 8],
    pub name_len: [u8; 2],
}

impl_as_bytes!(BtrfsInodeRef { index, name_len });

// Extent item.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsExtentItem {
    pub refs: [u8; 8],
    pub generation: [u8; 8],
    pub flags: [u8; 8],
}

impl_as_bytes!(BtrfsExtentItem {
    refs,
    generation,
    flags,
});

// Device extent.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsDevExtent {
    pub chunk_tree: [u8; 8],
    pub chunk_objectid: [u8; 8],
    pub chunk_offset: [u8; 8],
    pub length: [u8; 8],
    pub chunk_tree_uuid: [u8; BTRFS_UUID_SIZE],
}

impl_as_bytes!(BtrfsDevExtent {
    chunk_tree,
    chunk_objectid,
    chunk_offset,
    length,
    chunk_tree_uuid,
});

// Free space info.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsFreeSpaceInfo {
    pub extent_count: [u8; 4],
    pub flags: [u8; 4],
}

impl_as_bytes!(BtrfsFreeSpaceInfo {
    extent_count,
    flags
});

// Device stats item.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsDevStatsItem {
    pub values: [[u8; 8]; 5],
}

impl_as_bytes!(BtrfsDevStatsItem { values });

// Directory item (fixed-size portion, name follows).
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub(super) struct BtrfsDirItem {
    pub location: BtrfsDiskKey,
    pub transid: [u8; 8],
    pub data_len: [u8; 2],
    pub name_len: [u8; 2],
    pub type_: u8,
}

impl_as_bytes!(BtrfsDirItem {
    location,
    transid,
    data_len,
    name_len,
    type_,
});

// Superblock structure (4096 bytes).
#[repr(C, packed)]
pub(super) struct BtrfsSuperBlock {
    pub csum: [u8; BTRFS_CSUM_SIZE],
    pub fsid: [u8; BTRFS_FSID_SIZE],
    pub bytenr: [u8; 8],
    pub flags: [u8; 8],
    pub magic: [u8; 8],
    pub generation: [u8; 8],
    pub root: [u8; 8],
    pub chunk_root: [u8; 8],
    pub log_root: [u8; 8],
    pub log_root_transid: [u8; 8],
    pub total_bytes: [u8; 8],
    pub bytes_used: [u8; 8],
    pub root_dir_objectid: [u8; 8],
    pub num_devices: [u8; 8],
    pub sectorsize: [u8; 4],
    pub nodesize: [u8; 4],
    pub leafsize: [u8; 4],
    pub stripesize: [u8; 4],
    pub sys_chunk_array_size: [u8; 4],
    pub chunk_root_generation: [u8; 8],
    pub compat_flags: [u8; 8],
    pub compat_ro_flags: [u8; 8],
    pub incompat_flags: [u8; 8],
    pub csum_type: [u8; 2],
    pub root_level: u8,
    pub chunk_root_level: u8,
    pub log_root_level: u8,
    pub dev_item: BtrfsDevItem,
    pub label: [u8; BTRFS_LABEL_SIZE],
    pub cache_generation: [u8; 8],
    pub uuid_tree_generation: [u8; 8],
    pub metadata_uuid: [u8; BTRFS_FSID_SIZE],
    pub nr_global_roots: [u8; 8],
    pub reserved: [u8; 216], // 27 * 8 = 216 bytes
    pub sys_chunk_array: [u8; BTRFS_SYSTEM_CHUNK_ARRAY_SIZE],
    pub super_roots: [u8; 672], // 4 * 168 = 672 bytes (btrfs_root_backup)
    pub padding: [u8; 565],
}

impl_as_bytes!(BtrfsSuperBlock {
    csum,
    fsid,
    bytenr,
    flags,
    magic,
    generation,
    root,
    chunk_root,
    log_root,
    log_root_transid,
    total_bytes,
    bytes_used,
    root_dir_objectid,
    num_devices,
    sectorsize,
    nodesize,
    leafsize,
    stripesize,
    sys_chunk_array_size,
    chunk_root_generation,
    compat_flags,
    compat_ro_flags,
    incompat_flags,
    csum_type,
    root_level,
    chunk_root_level,
    log_root_level,
    dev_item,
    label,
    cache_generation,
    uuid_tree_generation,
    metadata_uuid,
    nr_global_roots,
    reserved,
    sys_chunk_array,
    super_roots,
    padding,
});

impl BtrfsSuperBlock {
    #[must_use = "dropping it discards the initialised superblock"]
    pub(super) const fn new() -> Self {
        Self {
            csum: [0; BTRFS_CSUM_SIZE],
            fsid: [0; BTRFS_FSID_SIZE],
            bytenr: [0; 8],
            flags: [0; 8],
            magic: [0; 8],
            generation: [0; 8],
            root: [0; 8],
            chunk_root: [0; 8],
            log_root: [0; 8],
            log_root_transid: [0; 8],
            total_bytes: [0; 8],
            bytes_used: [0; 8],
            root_dir_objectid: [0; 8],
            num_devices: [0; 8],
            sectorsize: [0; 4],
            nodesize: [0; 4],
            leafsize: [0; 4],
            stripesize: [0; 4],
            sys_chunk_array_size: [0; 4],
            chunk_root_generation: [0; 8],
            compat_flags: [0; 8],
            compat_ro_flags: [0; 8],
            incompat_flags: [0; 8],
            csum_type: [0; 2],
            root_level: 0,
            chunk_root_level: 0,
            log_root_level: 0,
            dev_item: BtrfsDevItem::new(),
            label: [0; BTRFS_LABEL_SIZE],
            cache_generation: [0; 8],
            uuid_tree_generation: [0; 8],
            metadata_uuid: [0; BTRFS_FSID_SIZE],
            nr_global_roots: [0; 8],
            reserved: [0; 216],
            sys_chunk_array: [0; BTRFS_SYSTEM_CHUNK_ARRAY_SIZE],
            super_roots: [0; 672],
            padding: [0; 565],
        }
    }
}

impl Default for BtrfsSuperBlock {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[cfg(feature = "std")]
mod tests {
    use core::mem::size_of;

    use super::*;

    #[test]
    fn on_disk_struct_sizes_match_btrfs_wire_format() {
        // ASSERT
        assert_eq!(size_of::<BtrfsDiskKey>(), 17);
        assert_eq!(size_of::<BtrfsItem>(), 25);
        assert_eq!(size_of::<BtrfsHeader>(), 101);
        assert_eq!(size_of::<BtrfsDevItem>(), 98);
        assert_eq!(size_of::<BtrfsStripe>(), 32);
        assert_eq!(size_of::<BtrfsChunk>(), 48);
        assert_eq!(size_of::<BtrfsBlockGroupItem>(), 24);
        assert_eq!(size_of::<BtrfsTimespec>(), 12);
        assert_eq!(size_of::<BtrfsInodeItem>(), 160);
        assert_eq!(size_of::<BtrfsRootItem>(), 439);
        assert_eq!(size_of::<BtrfsInodeRef>(), 10);
        assert_eq!(size_of::<BtrfsExtentItem>(), 24);
        assert_eq!(size_of::<BtrfsDevExtent>(), 48);
        assert_eq!(size_of::<BtrfsFreeSpaceInfo>(), 8);
        assert_eq!(size_of::<BtrfsDevStatsItem>(), 40);
        assert_eq!(size_of::<BtrfsDirItem>(), 30);
        assert_eq!(size_of::<BtrfsSuperBlock>(), BTRFS_SUPER_INFO_SIZE);
    }

    #[test]
    fn superblock_serializes_exactly_4096_bytes() {
        // ARRANGE
        let superblock = BtrfsSuperBlock::new();
        let mut bytes = [0_u8; BTRFS_SUPER_INFO_SIZE];

        // ACT
        let written = superblock.write_to(&mut bytes);

        // ASSERT
        assert_eq!(written, Some(BTRFS_SUPER_INFO_SIZE));
    }

    #[test]
    fn new_constructors_produce_zeroed_structures() {
        // ARRANGE
        let header = BtrfsHeader::new();
        let dev_item = BtrfsDevItem::new();
        let superblock = BtrfsSuperBlock::new();
        let mut header_bytes = [0_u8; size_of::<BtrfsHeader>()];
        let mut dev_item_bytes = [0_u8; size_of::<BtrfsDevItem>()];
        let mut superblock_bytes = [0_u8; BTRFS_SUPER_INFO_SIZE];

        // ACT
        let header_written = header.write_to(&mut header_bytes);
        let dev_item_written = dev_item.write_to(&mut dev_item_bytes);
        let superblock_written = superblock.write_to(&mut superblock_bytes);

        // ASSERT
        assert_eq!(header_written, Some(header_bytes.len()));
        assert_eq!(dev_item_written, Some(dev_item_bytes.len()));
        assert_eq!(superblock_written, Some(superblock_bytes.len()));
        assert!(header_bytes.iter().all(|&byte| byte == 0));
        assert!(dev_item_bytes.iter().all(|&byte| byte == 0));
        assert!(superblock_bytes.iter().all(|&byte| byte == 0));
    }

    #[test]
    fn disk_key_serializes_little_endian_fields() {
        // ARRANGE
        let mut key = BtrfsDiskKey {
            objectid: [0; 8],
            type_: 0,
            offset: [0; 8],
        };
        key.objectid.copy_from_slice(&7_u64.to_le_bytes());
        key.type_ = 84;
        key.offset.copy_from_slice(&9_u64.to_le_bytes());
        let mut bytes = [0_u8; size_of::<BtrfsDiskKey>()];

        // ACT
        let written = key.write_to(&mut bytes);

        // ASSERT
        assert_eq!(written, Some(bytes.len()));
        assert_eq!(bytes.get(0..8), Some(7_u64.to_le_bytes().as_slice()));
        assert_eq!(bytes.get(8), Some(&84));
        assert_eq!(bytes.get(9..17), Some(9_u64.to_le_bytes().as_slice()));
    }

    #[test]
    fn write_to_copies_serialized_bytes() {
        // ARRANGE
        let mut timespec = BtrfsTimespec {
            sec: [0; 8],
            nsec: [0; 4],
        };
        timespec.sec.copy_from_slice(&1_234_u64.to_le_bytes());
        let mut data = [0_u8; size_of::<BtrfsTimespec>()];

        // ACT
        let written = timespec.write_to(&mut data);

        // ASSERT
        assert_eq!(written, Some(12));
        assert_eq!(data.get(0..8), Some(1_234_u64.to_le_bytes().as_slice()));
    }

    #[test]
    fn write_to_rejects_short_destination() {
        // ARRANGE
        let item = BtrfsInodeRef {
            index: [0; 8],
            name_len: [0; 2],
        };
        let mut dest = [0_u8; 9];

        // ACT
        let written = item.write_to(&mut dest);

        // ASSERT
        assert_eq!(written, None);
    }
}
