//! FAT image building API.

pub(crate) mod clusters;
mod write;

use std::io::{Read, Write};

use clusters::assign_clusters;
use write::{pad_to_image, stream_reader, write_metadata};

use crate::arena::Scratch;
use crate::error::{FatError, Result};
use crate::name::short::{NAME_LEN, ShortNames};
use crate::tree::DirIndex;
use crate::types::{FileMeta, FsInfo, MAX_IMAGE_SIZE, MIN_IMAGE_SIZE, Precomputed, SECTOR_SIZE};
use crate::{dir, layout};

/// Bytes reserved for directory clusters and FAT overhead when sizing a volume.
const DIRECTORY_OVERHEAD: u64 = 1 << 20;
/// Free space kept available on volumes sized by [`image_size_for`].
pub const FREE_SLACK: u64 = 4 << 20;

/// Returns the smallest FAT32 volume that fits `total_data` bytes of file data.
///
/// # Errors
///
/// Returns [`FatError::VolumeTooLarge`] when the payload cannot fit in a FAT32 volume.
pub fn image_size_for(total_data: u64) -> Result<u64> {
    let target = total_data
        .saturating_add(DIRECTORY_OVERHEAD)
        .saturating_add(FREE_SLACK);
    if target > MAX_IMAGE_SIZE {
        return Err(FatError::VolumeTooLarge);
    }
    let mut size = target
        .max(MIN_IMAGE_SIZE)
        .next_multiple_of(SECTOR_SIZE)
        .min(MAX_IMAGE_SIZE);
    loop {
        let geometry = layout::compute(size)?;
        let capacity = geometry
            .data_cluster_count
            .saturating_mul(geometry.spc)
            .saturating_mul(SECTOR_SIZE);
        if capacity >= target {
            return Ok(size);
        }
        if size >= MAX_IMAGE_SIZE {
            return Err(FatError::VolumeTooLarge);
        }
        size = size
            .saturating_add(FREE_SLACK)
            .next_multiple_of(SECTOR_SIZE)
            .min(MAX_IMAGE_SIZE);
    }
}

/// Precomputes all FAT metadata from file paths and sizes.
///
/// # Errors
///
/// Returns [`FatError::ImageTooLarge`], [`FatError::ImageTooSmall`] or [`FatError::NoGeometry`] when
/// the image size is invalid, [`FatError::ScratchTooSmall`] when the caller-provided scratch cannot
/// hold the index, [`FatError::NoAlias`] when a directory entry cannot be named, or
/// [`FatError::FileTooLarge`], [`FatError::NeedClusters`], [`FatError::ClusterIndexOutOfRange`],
/// [`FatError::ClusterCountOverflow`] or [`FatError::ClusterOverflow`] when cluster assignment
/// fails.
pub fn precompute<'a, 's>(
    files: &'a [FileMeta<'a>],
    image_size: u64,
    scratch: Scratch<'s>,
) -> Result<Precomputed<'a, 's>> {
    let layout = layout::compute(image_size)?;
    let views = scratch.split(files)?;
    let tree = DirIndex::collect(files, views);
    let aliases = assign_aliases(&tree, files)?;
    let dir_sizes = dir::sizes(&tree, files, &aliases);
    let cluster_map = assign_clusters(files, &layout, &dir_sizes)?;
    let fs_info = FsInfo::from_map(&cluster_map, &layout);

    Ok(Precomputed {
        layout,
        files,
        tree,
        aliases,
        cluster_map,
        fs_info,
        image_size,
    })
}

/// Builds a FAT image by writing precomputed metadata and streaming file data.
///
/// # Errors
///
/// Returns [`FatError::Io`] when writing fails, or [`FatError::ShortRead`] when a reader returns EOF before its declared size.
pub fn build<R: Read, W: Write>(
    precomputed: &Precomputed<'_, '_>,
    readers: &mut [R],
    writer: &mut W,
) -> Result<()> {
    let mut counted = write_metadata(writer, precomputed)?;
    let cluster_bytes = precomputed.layout.spc.wrapping_mul(SECTOR_SIZE);
    for (index, reader) in readers.iter_mut().enumerate() {
        let size = precomputed
            .cluster_map
            .file_sizes
            .get(index)
            .copied()
            .unwrap_or(0);
        stream_reader(&mut counted, reader, size, cluster_bytes)?;
    }
    pad_to_image(&mut counted, precomputed.image_size)?;

    Ok(())
}

/// Formats a writable target as an empty FAT volume.
///
/// # Errors
///
/// Returns [`FatError::ImageTooLarge`], [`FatError::ImageTooSmall`] or [`FatError::NoGeometry`] when
/// the size is invalid, or [`FatError::Io`] when writing the metadata fails.
pub fn format<W: Write>(writer: &mut W, size: u64) -> Result<()> {
    // `format` writes an empty filesystem: one directory, no files.
    const EMPTY_WORDS: usize = 9;
    let mut words = [0_u64; EMPTY_WORDS];
    debug_assert_eq!(
        Scratch::words_for(&[]),
        EMPTY_WORDS,
        "format's scratch must fit an empty index"
    );
    let precomputed = precompute(&[], size, Scratch::new(&mut words))?;

    write_metadata(writer, &precomputed)?;

    Ok(())
}

fn assign_aliases<'a>(
    tree: &DirIndex<'_>,
    files: &'a [FileMeta<'a>],
) -> Result<Vec<Vec<[u8; NAME_LEN]>>> {
    (0..tree.len())
        .map(|dir_index| {
            let mut names = ShortNames::new();
            tree.entries(files, dir_index)
                .map(|(name, _)| names.assign(name))
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{FAT32_MIN_CLUSTERS, MAX_IMAGE_SIZE};

    #[test]
    fn image_size_leaves_the_configured_slack() {
        // ARRANGE
        let total_data = 69 * 1024 * 1024;

        // ACT
        let size = image_size_for(total_data).expect("size must compute");
        let geometry = layout::compute(size).expect("geometry must compute");
        let capacity = geometry.data_cluster_count * geometry.spc * SECTOR_SIZE;

        // ASSERT
        assert!(
            capacity >= total_data + FREE_SLACK,
            "sized volumes must keep {FREE_SLACK} bytes free"
        );
        assert_eq!(size.rem_euclid(SECTOR_SIZE), 0, "size is sector aligned");
    }

    #[test]
    fn image_size_is_monotonic_in_the_payload() {
        // ARRANGE / ACT
        let small = image_size_for(1024).expect("small must compute");
        let large = image_size_for(64 * 1024 * 1024).expect("large must compute");

        // ASSERT
        assert!(large > small, "larger payloads need larger volumes");
    }

    #[test]
    fn image_size_uses_the_fat32_floor_for_tiny_payloads() {
        // ARRANGE / ACT
        let size = image_size_for(0).expect("empty payload must compute");
        let geometry = layout::compute(size).expect("geometry must compute");

        // ASSERT
        assert!(
            geometry.data_cluster_count >= FAT32_MIN_CLUSTERS,
            "tiny volumes must still be FAT32"
        );
        assert!(size >= MIN_IMAGE_SIZE, "minimum image size");
    }

    #[test]
    fn image_size_rejects_oversized_payloads() {
        // ARRANGE
        let oversized = [MAX_IMAGE_SIZE, u64::MAX];

        // ACT / ASSERT
        // Both exceed the ceiling once the slack is added; u64::MAX also saturates it.
        for payload in oversized {
            let result = image_size_for(payload);
            assert!(
                matches!(result, Err(FatError::VolumeTooLarge)),
                "payload of {payload} bytes must be rejected"
            );
        }
    }

    #[test]
    fn image_size_at_the_ceiling_reports_volume_too_large() {
        // ARRANGE
        let payload = MAX_IMAGE_SIZE
            .saturating_sub(DIRECTORY_OVERHEAD)
            .saturating_sub(FREE_SLACK);

        // ACT
        let result = image_size_for(payload);

        // ASSERT
        // The payload fits the ceiling but the data region cannot hold it; the loop end reports VolumeTooLarge.
        assert!(
            matches!(result, Err(FatError::VolumeTooLarge)),
            "the FAT32 data region must reject payloads it cannot hold"
        );
    }

    #[test]
    fn precompute_rejects_files_larger_than_a_fat32_entry() {
        // ARRANGE
        let entry_max = u64::from(u32::MAX);
        let files = &[FileMeta::new("big.bin", entry_max.saturating_add(1))];
        let mut words = vec![0_u64; Scratch::words_for(files)];

        // ACT
        let result = precompute(files, 5_u64 * 1024 * 1024 * 1024, Scratch::new(&mut words));

        // ASSERT
        assert!(
            matches!(
                result,
                Err(FatError::FileTooLarge { size, max })
                    if size == entry_max.saturating_add(1) && max == entry_max
            ),
            "files over 4 GiB must not fit"
        );
    }

    #[test]
    fn format_writes_a_bootable_empty_volume() {
        // ARRANGE
        let size = 36 * 1024 * 1024;
        let mut buf = vec![0xAA_u8; usize::try_from(size).unwrap_or(0)];
        let mut target = buf.as_mut_slice();

        // ACT
        format(&mut target, size).expect("format must succeed");

        // ASSERT
        assert_eq!(buf.get(510..512), Some(&[0x55, 0xAA][..]), "boot signature");
        assert_eq!(buf.get(3..11), Some(&b"MSWIN4.1"[..]), "OEM ID");
        assert_eq!(
            u64::try_from(buf.len()).unwrap_or(u64::MAX),
            size,
            "the target keeps its size"
        );
        assert_eq!(buf.last(), Some(&0xAA), "free space must be left untouched");
    }
}
