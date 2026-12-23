//! Cluster ranges assigned by the builder.

use crate::arena::ClusterRegions;
use crate::error::{FatError, Result};
use crate::units::ClusterId;

/// Cluster ranges assigned to every directory, then to every file.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Map<'a> {
    dir_starts: &'a [u64],
    dir_counts: &'a [u64],
    file_starts: &'a [u64],
    file_counts: &'a [u64],
}

impl<'a> Map<'a> {
    /// Slices the regions down to the directories and files actually assigned.
    pub(crate) fn from_regions(regions: ClusterRegions<'a>, dirs: usize, files: usize) -> Self {
        let ClusterRegions {
            dir_starts,
            dir_counts,
            file_starts,
            file_counts,
        } = regions;

        Self {
            dir_starts: dir_starts.get(..dirs).unwrap_or(&[]),
            dir_counts: dir_counts.get(..dirs).unwrap_or(&[]),
            file_starts: file_starts.get(..files).unwrap_or(&[]),
            file_counts: file_counts.get(..files).unwrap_or(&[]),
        }
    }

    /// Number of directories with an assigned cluster range.
    pub(crate) const fn dir_len(&self) -> usize {
        self.dir_starts.len()
    }

    /// Number of files with an assigned cluster range.
    pub(crate) const fn file_len(&self) -> usize {
        self.file_starts.len()
    }

    /// First cluster of a directory.
    pub(crate) fn dir_start(&self, dir_index: usize) -> Option<ClusterId> {
        as_cluster(self.dir_starts.get(dir_index).copied())
    }

    /// Clusters allocated to a directory.
    pub(crate) fn dir_count(&self, dir_index: usize) -> Option<u32> {
        as_u32(self.dir_counts.get(dir_index).copied())
    }

    /// First cluster of a file.
    pub(crate) fn file_start(&self, file_index: usize) -> Option<ClusterId> {
        as_cluster(self.file_starts.get(file_index).copied())
    }

    /// Clusters allocated to a file.
    pub(crate) fn file_count(&self, file_index: usize) -> Option<u64> {
        self.file_counts.get(file_index).copied()
    }

    /// Total clusters allocated to directories and files.
    pub(crate) fn used_clusters(&self) -> Result<u64> {
        let dirs = sum_counts(self.dir_counts)?;
        let files = sum_counts(self.file_counts)?;

        dirs.checked_add(files).ok_or(FatError::ClusterOverflow)
    }
}

fn sum_counts(counts: &[u64]) -> Result<u64> {
    counts.iter().try_fold(0_u64, |total, &count| {
        total.checked_add(count).ok_or(FatError::ClusterOverflow)
    })
}

fn as_u32(word: Option<u64>) -> Option<u32> {
    let word = word?;

    u32::try_from(word).ok()
}

fn as_cluster(word: Option<u64>) -> Option<ClusterId> {
    let word = word?;

    ClusterId::try_from(word).ok()
}
