//! Cluster ranges assigned by the builder.

use crate::arena::ClusterRegions;

/// Cluster ranges assigned to every directory, then to every file.
///
/// Every word stored here is written by `assign_clusters` and fits in 32 bits, which is why the
/// accessors can return `None` when a conversion fails while `used_clusters` sums the same words
/// unfiltered.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClusterMap<'a> {
    dir_starts: &'a [u64],
    dir_counts: &'a [u64],
    file_starts: &'a [u64],
    file_counts: &'a [u64],
}

impl<'a> ClusterMap<'a> {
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
    pub(crate) fn dir_start(&self, dir_index: usize) -> Option<u32> {
        word_as_cluster(self.dir_starts.get(dir_index).copied())
    }

    /// Clusters allocated to a directory.
    pub(crate) fn dir_count(&self, dir_index: usize) -> Option<u32> {
        word_as_cluster(self.dir_counts.get(dir_index).copied())
    }

    /// First cluster of a file.
    pub(crate) fn file_start(&self, file_index: usize) -> Option<u32> {
        word_as_cluster(self.file_starts.get(file_index).copied())
    }

    /// Clusters allocated to a file.
    pub(crate) fn file_count(&self, file_index: usize) -> Option<u64> {
        self.file_counts.get(file_index).copied()
    }

    /// Total clusters allocated to directories and files.
    pub(crate) fn used_clusters(&self) -> u64 {
        let dirs = self.dir_counts.iter().sum::<u64>();
        let files = self.file_counts.iter().sum::<u64>();

        dirs.saturating_add(files)
    }
}

fn word_as_cluster(word: Option<u64>) -> Option<u32> {
    let word = word?;

    u32::try_from(word).ok()
}
