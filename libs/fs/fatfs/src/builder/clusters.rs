//! Cluster allocation for the FAT image.

use crate::arena::ClusterRegions;
use crate::cluster::Map;
use crate::error::{FatError, Result};
use crate::types::{FatLayout, FileMeta, ROOT_CLUSTER, SECTOR_SIZE};
use crate::units::ClusterId;

/// Assigns a contiguous cluster range to every directory, then to every file.
///
/// # Errors
///
/// Returns [`FatError::FileTooLarge`], [`FatError::ClusterIndexOutOfRange`],
/// [`FatError::ClusterCountOverflow`], [`FatError::ClusterOverflow`] or
/// [`FatError::NeedClusters`] when the payload does not fit the volume.
pub(crate) fn assign<'s>(
    files: &[FileMeta<'_>],
    layout: &FatLayout,
    dir_sizes: impl Iterator<Item = Result<u64>>,
    regions: ClusterRegions<'s>,
    dirs: usize,
) -> Result<Map<'s>> {
    let cluster_bytes = layout
        .spc
        .checked_mul(SECTOR_SIZE)
        .filter(|&bytes| bytes != 0)
        .ok_or(FatError::NoGeometry)?;
    let mut next_cluster = ROOT_CLUSTER;
    let mut assigned = 0_usize;
    let dir_slots = regions
        .dir_starts
        .iter_mut()
        .zip(regions.dir_counts.iter_mut());
    for (size, (start, count)) in dir_sizes.take(dirs).zip(dir_slots) {
        let clusters = size?.div_ceil(cluster_bytes);
        *start = u64::from(next_cluster.get());
        *count =
            u64::from(u32::try_from(clusters).map_err(|_conv| FatError::ClusterCountOverflow)?);
        next_cluster = advance(next_cluster, clusters)?;
        assigned = assigned.checked_add(1).ok_or(FatError::ClusterOverflow)?;
    }
    check_directory_slots(assigned, dirs);

    let file_slots = regions
        .file_starts
        .iter_mut()
        .zip(regions.file_counts.iter_mut());
    for (file, (start, count)) in files.iter().zip(file_slots) {
        if file.size > u64::from(u32::MAX) {
            return Err(FatError::FileTooLarge {
                size: file.size,
                max: u64::from(u32::MAX),
            });
        }
        let clusters = file.size.div_ceil(cluster_bytes);
        *start = u64::from(next_cluster.get());
        *count = clusters;
        next_cluster = advance(next_cluster, clusters)?;
    }

    let used = next_cluster
        .get()
        .checked_sub(ROOT_CLUSTER.get())
        .ok_or(FatError::ClusterOverflow)?;
    let used = u64::from(used);
    if used > layout.data_cluster_count {
        return Err(FatError::NeedClusters {
            needed: used,
            available: layout.data_cluster_count,
        });
    }

    Ok(Map::from_regions(regions, dirs, files.len()))
}

fn check_directory_slots(assigned: usize, dirs: usize) {
    assert_eq!(assigned, dirs, "every directory needs a cluster range");
}

fn advance(next_cluster: ClusterId, count: u64) -> Result<ClusterId> {
    next_cluster
        .checked_add(count)
        .ok_or(FatError::ClusterOverflow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::SectorCount;

    fn layout(data_cluster_count: u64) -> FatLayout {
        FatLayout {
            total_sectors: SectorCount::new(139_528),
            reserved_sectors: SectorCount::new(8),
            fat_sectors: SectorCount::new(546),
            spc: SectorCount::new(2),
            data_cluster_count,
        }
    }

    fn regions(store: &mut [u64], dirs: usize, files: usize) -> ClusterRegions<'_> {
        let (dir_starts, rest) = store.split_at_mut(dirs);
        let (dir_counts, rest) = rest.split_at_mut(dirs);
        let (file_starts, file_counts) = rest.split_at_mut(files);

        ClusterRegions {
            dir_starts,
            dir_counts,
            file_starts,
            file_counts,
        }
    }

    #[test]
    fn directories_are_allocated_before_files() {
        // ARRANGE
        let files = &[FileMeta::new("a.bin", 1024), FileMeta::new("b.bin", 1)];
        let mut store = [0_u64; 8];

        // ACT
        let map = assign(
            files,
            &layout(1024),
            [Ok(3072_u64), Ok(1024)].into_iter(),
            regions(&mut store, 2, 2),
            2,
        )
        .expect("map");

        // ASSERT
        assert_eq!(map.dir_start(0).map(ClusterId::get), Some(2), "root first");
        assert_eq!(
            map.dir_start(1).map(ClusterId::get),
            Some(5),
            "then the child directory"
        );
        assert_eq!(map.dir_count(0), Some(3), "three clusters");
        assert_eq!(map.dir_count(1), Some(1), "one cluster");
        assert_eq!(
            map.file_start(0).map(ClusterId::get),
            Some(6),
            "files follow the directories"
        );
        assert_eq!(
            map.file_start(1).map(ClusterId::get),
            Some(7),
            "files follow each other"
        );
        assert_eq!(map.file_count(0), Some(1), "one cluster");
        assert_eq!(map.file_count(1), Some(1), "one cluster");
        assert_eq!(
            map.used_clusters().expect("used clusters must compute"),
            6,
            "four directory and two file clusters"
        );
    }

    #[test]
    fn partial_clusters_are_rounded_up() {
        // ARRANGE
        let files = &[FileMeta::new("a.bin", 1), FileMeta::new("b.bin", 2048)];
        let mut store = [0_u64; 6];

        // ACT
        let map = assign(
            files,
            &layout(1024),
            [Ok(64_u64)].into_iter(),
            regions(&mut store, 1, 2),
            1,
        )
        .expect("map");

        // ASSERT
        assert_eq!(map.dir_count(0), Some(1), "64 bytes still take a cluster");
        assert_eq!(map.file_count(0), Some(1), "1 byte takes a cluster");
        assert_eq!(map.file_count(1), Some(2), "2048 bytes take two clusters");
    }

    #[test]
    fn all_clusters_used_exactly_is_accepted() {
        // ARRANGE
        let files = &[FileMeta::new("a.bin", 512)];
        let mut exact_store = [0_u64; 4];
        let mut short_store = [0_u64; 4];
        let exact = FatLayout {
            total_sectors: SectorCount::new(32),
            reserved_sectors: SectorCount::new(8),
            fat_sectors: SectorCount::new(1),
            spc: SectorCount::new(1),
            data_cluster_count: 2,
        };

        // ACT
        let accepted = assign(
            files,
            &exact,
            [Ok(512_u64)].into_iter(),
            regions(&mut exact_store, 1, 1),
            1,
        );
        let rejected = assign(
            files,
            &FatLayout {
                data_cluster_count: 1,
                ..exact
            },
            [Ok(512_u64)].into_iter(),
            regions(&mut short_store, 1, 1),
            1,
        );

        // ASSERT
        assert!(accepted.is_ok(), "an exact fit must be accepted");
        assert!(
            matches!(
                rejected,
                Err(FatError::NeedClusters {
                    needed: 2,
                    available: 1
                })
            ),
            "one cluster short must be rejected"
        );
    }

    #[test]
    fn oversized_payloads_are_rejected() {
        // ARRANGE
        let files = &[FileMeta::new("a.bin", 3 * 1024)];
        let mut store = [0_u64; 4];

        // ACT
        let result = assign(
            files,
            &layout(2),
            [Ok(1024_u64)].into_iter(),
            regions(&mut store, 1, 1),
            1,
        );

        // ASSERT
        assert!(
            matches!(
                result,
                Err(FatError::NeedClusters {
                    needed: 4,
                    available: 2
                })
            ),
            "the layout must provide enough clusters"
        );
    }

    #[test]
    fn files_above_four_gibibytes_are_rejected() {
        // ARRANGE
        let entry_max = u64::from(u32::MAX);
        let oversize = entry_max.checked_add(1).expect("one over u32 must fit");
        let files = &[FileMeta::new("big.bin", oversize)];
        let mut store = [0_u64; 2];

        // ACT
        let result = assign(
            files,
            &layout(1024),
            core::iter::empty(),
            regions(&mut store, 0, 1),
            0,
        );

        // ASSERT
        assert!(
            matches!(
                result,
                Err(FatError::FileTooLarge { size, max })
                    if size == oversize && max == entry_max
            ),
            "FAT32 sizes are 32 bits wide"
        );
    }
}
