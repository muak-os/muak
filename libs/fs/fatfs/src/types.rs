//! Core types and constants for FAT filesystem operations.

use crate::cluster::Map;
use crate::error::{FatError, Result};
use crate::name::alias;
use crate::tree;
use crate::units::{ClusterId, SectorCount};

/// Sector size in bytes used for all FAT layouts.
pub(crate) const SECTOR_SIZE: u64 = 512;
/// Bytes in one page used to align the FAT data region.
pub(crate) const DATA_ALIGN_BYTES: u64 = 4 * 1024;
/// Sectors in one page used to align the FAT data region.
pub(crate) const DATA_ALIGN_SECTORS: u64 = DATA_ALIGN_BYTES.div_euclid(SECTOR_SIZE);
/// Number of FAT copies written to disk.
pub(crate) const FAT_COUNT: u64 = 2;
/// First usable data cluster number.
pub(crate) const ROOT_CLUSTER: ClusterId = ClusterId::new(2);

/// End-of-chain marker for FAT32.
pub(crate) const FAT32_EOC: u32 = 0x0FFF_FFFF;
/// Sentinel for an unknown cluster number in the `FSInfo` sector.
pub(crate) const UNKNOWN_CLUSTER: u32 = 0xFFFF_FFFF;

/// Directory entry attribute bit for directories.
pub(crate) const ATTR_DIRECTORY: u8 = 0x10;
/// Directory entry attribute bit for archive.
pub(crate) const ATTR_ARCHIVE: u8 = 0x20;
/// Directory entry attribute value for LFN entries.
pub(crate) const ATTR_LFN: u8 = 0x0F;
/// Directory entry attribute value for the volume label.
pub(crate) const ATTR_VOLUME_ID: u8 = 0x08;

/// Default volume serial number.
pub(crate) const VOLUME_ID: u32 = 0x1234_5678;

/// Sector holding the `FSInfo` structure.
pub(crate) const FSINFO_SECTOR: u16 = 1;
/// Sector holding the backup copy of the boot sector.
pub(crate) const BACKUP_BOOT_SECTOR: u16 = 6;
/// Smallest reserved region that holds the boot sector, `FSInfo` and its backup.
pub(crate) const MIN_RESERVED_SECTORS: u64 = 7;

/// Minimum cluster count for FAT32.
pub(crate) const FAT32_MIN_CLUSTERS: u64 = 0xFFF5;
/// Sectors reserved before the first FAT copy.
pub(crate) const RESERVED_SECTORS: u64 = 8;
/// Bytes per FAT32 table entry.
pub(crate) const FAT_ENTRY_SIZE: u64 = 4;

const _: () = assert!(
    RESERVED_SECTORS >= MIN_RESERVED_SECTORS,
    "the reserved region must hold the boot sector, FSInfo and its backup"
);
const _: () = assert!(
    FSINFO_SECTOR < BACKUP_BOOT_SECTOR,
    "the FSInfo sector must precede the backup boot sector"
);
const _: () = assert!(
    DATA_ALIGN_SECTORS.is_multiple_of(FAT_COUNT),
    "the data alignment must be a multiple of the FAT copies"
);
const _: () = assert!(
    RESERVED_SECTORS.is_multiple_of(FAT_COUNT),
    "the reserved region must be a multiple of the FAT copies"
);

/// Smallest total image size in bytes that the builder can format as FAT32.
pub const MIN_IMAGE_SIZE: u64 = crate::layout::min_image_size();

/// Largest total image size in bytes the builder can format as FAT32.
pub const MAX_IMAGE_SIZE: u64 = 0xFFFF_FFFF_u64 * SECTOR_SIZE;

/// FAT volume label: 11 bytes, space padded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeLabel([u8; 11]);

impl VolumeLabel {
    /// Conventional label used when the caller has no preference.
    pub const DEFAULT: Self = Self(*b"NO NAME    ");

    /// Wraps the raw 11-byte label field.
    ///
    /// The caller is responsible for valid FAT label content (space padded).
    #[must_use = "dropping it discards the label"]
    pub const fn new(label: [u8; 11]) -> Self {
        Self(label)
    }

    /// Returns the raw label field.
    #[must_use = "the returned label bytes should be written or inspected"]
    pub const fn as_bytes(&self) -> &[u8; 11] {
        &self.0
    }
}

/// Metadata for a file in a FAT filesystem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileMeta<'a> {
    /// Path of the file relative to the filesystem root.
    pub path: &'a str,
    /// Size of the file in bytes.
    pub size: u64,
}

impl<'a> FileMeta<'a> {
    /// Creates a new `FileMeta` with the given path and size.
    #[must_use = "dropping it discards the file metadata"]
    pub const fn new(path: &'a str, size: u64) -> Self {
        Self { path, size }
    }
}

/// Precomputed FAT filesystem metadata.
#[derive(Debug)]
pub struct Precomputed<'a, 's> {
    pub(crate) layout: FatLayout,
    pub(crate) label: VolumeLabel,
    pub(crate) files: &'a [FileMeta<'a>],
    pub(crate) tree: tree::DirIndex<'s>,
    pub(crate) aliases: alias::Aliases<'s>,
    pub(crate) cluster_map: Map<'s>,
    pub(crate) fs_info: FsInfo,
    #[cfg(feature = "alloc")]
    pub(crate) image_size: u64,
}

/// Free space accounting written to the `FSInfo` sector.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FsInfo {
    pub(crate) free_clusters: u32,
    pub(crate) next_free: u32,
}

impl FsInfo {
    /// Derives the free space accounting from an allocated cluster map.
    ///
    /// # Errors
    ///
    /// Returns an error when the map uses more clusters than the layout holds
    /// or its cluster numbers do not fit FAT32.
    pub(crate) fn from_map(map: &Map<'_>, layout: &FatLayout) -> Result<Self> {
        let used = map.used_clusters()?;
        let free = layout
            .data_cluster_count
            .checked_sub(used)
            .ok_or(FatError::NeedClusters {
                needed: used,
                available: layout.data_cluster_count,
            })?;
        let next_free = if free == 0 {
            UNKNOWN_CLUSTER
        } else {
            let cluster = u64::from(ROOT_CLUSTER.get())
                .checked_add(used)
                .ok_or(FatError::ClusterOverflow)?;
            u32::try_from(cluster).map_err(|_conversion_error| FatError::ClusterIndexOutOfRange)?
        };
        let free_clusters =
            u32::try_from(free).map_err(|_conversion_error| FatError::ClusterCountOverflow)?;

        Ok(Self {
            free_clusters,
            next_free,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FatLayout {
    pub total_sectors: SectorCount,
    pub reserved_sectors: SectorCount,
    pub fat_sectors: SectorCount,
    pub spc: SectorCount,
    pub data_cluster_count: u64,
}

/// Returns the error for an image size or byte count that cannot be represented.
pub(crate) const fn image_overflow() -> FatError {
    FatError::ImageTooLarge {
        size: u64::MAX,
        max: MAX_IMAGE_SIZE,
    }
}
