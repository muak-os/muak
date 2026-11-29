//! Caller-provided scratch storage for precomputed index state.

use crate::error::{FatError, Result};
use crate::types::FileMeta;

/// Caller-provided `u64` storage for precomputed index state.
pub struct Scratch<'a> {
    words: &'a mut [u64],
}

impl<'a> Scratch<'a> {
    /// Returns an upper bound on the words [`crate::builder::precompute`] needs for `files`.
    ///
    /// The arena holds the directory index, the 8.3 aliases and the cluster map, so the bound
    /// covers everything `precompute` needs. Over-sizing is fine: splitting the arena only fails
    /// when the storage is too small. The arena must be split (`Scratch::split`) with the same `files`
    /// slice that was passed here, because the index resolves directory names through it.
    #[must_use = "the returned size determines the arena length"]
    pub fn words_for(files: &[FileMeta<'_>]) -> usize {
        let dirs = dir_bound(files);
        let files = files.len();

        dirs.saturating_mul(14)
            .saturating_add(files.saturating_mul(5))
            .saturating_add(1)
    }

    /// Wraps caller-provided storage.
    #[must_use = "the wrapped scratch must be used to build the index"]
    pub const fn new(words: &'a mut [u64]) -> Self {
        Self { words }
    }

    /// Number of words the storage holds.
    #[must_use = "the length reports whether the storage can hold the index"]
    pub const fn len(&self) -> usize {
        self.words.len()
    }

    /// Returns whether the storage holds no words.
    #[must_use = "the result reports whether the storage is empty"]
    pub const fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub(crate) fn split(self, files: &[FileMeta<'_>]) -> Result<Split<'a>> {
        let dirs = dir_bound(files);
        let needed = Self::words_for(files);
        let provided = self.words.len();
        if provided < needed {
            return Err(FatError::ScratchTooSmall { needed, provided });
        }

        let (dir_file, rest) = self.words.split_at_mut(dirs.saturating_mul(2));
        let (parent, rest) = rest.split_at_mut(dirs);
        let (file_start, rest) = rest.split_at_mut(dirs);
        let (file_len, rest) = rest.split_at_mut(dirs);
        let (sub_start, rest) = rest.split_at_mut(dirs);
        let (sub_len, rest) = rest.split_at_mut(dirs);
        let (cursor, rest) = rest.split_at_mut(dirs);
        let (sub_owner, rest) = rest.split_at_mut(dirs);
        let (file_owner, rest) = rest.split_at_mut(files.len());
        let (alias_starts, rest) = rest.split_at_mut(dirs.saturating_add(1));
        let (alias_names, rest) =
            rest.split_at_mut(dirs.saturating_add(files.len()).saturating_mul(2));
        let (dir_starts, rest) = rest.split_at_mut(dirs);
        let (dir_counts, rest) = rest.split_at_mut(dirs);
        let (file_starts, rest) = rest.split_at_mut(files.len());
        let (file_counts, _) = rest.split_at_mut(files.len());

        debug_assert_eq!(
            dirs.saturating_mul(9)
                .saturating_add(files.len())
                .saturating_add(alias_starts.len())
                .saturating_add(alias_names.len())
                .saturating_add(dir_starts.len())
                .saturating_add(dir_counts.len())
                .saturating_add(file_starts.len())
                .saturating_add(file_counts.len()),
            needed,
            "the split must cover the whole arena exactly"
        );

        Ok(Split {
            views: Views {
                dir_file,
                parent,
                file_start,
                file_len,
                sub_start,
                sub_len,
                cursor,
                file_owner,
                sub_owner,
            },
            alias_starts,
            alias_names,
            clusters: ClusterRegions {
                dir_starts,
                dir_counts,
                file_starts,
                file_counts,
            },
        })
    }
}

/// Index, alias and cluster views over one arena.
pub(crate) struct Split<'a> {
    pub(crate) views: Views<'a>,
    pub(crate) alias_starts: &'a mut [u64],
    pub(crate) alias_names: &'a mut [u64],
    pub(crate) clusters: ClusterRegions<'a>,
}

/// Cluster assignment storage over one arena.
pub(crate) struct ClusterRegions<'a> {
    pub(crate) dir_starts: &'a mut [u64],
    pub(crate) dir_counts: &'a mut [u64],
    pub(crate) file_starts: &'a mut [u64],
    pub(crate) file_counts: &'a mut [u64],
}

/// Disjoint views over one arena.
pub(crate) struct Views<'a> {
    pub(crate) dir_file: &'a mut [u64],
    pub(crate) parent: &'a mut [u64],
    pub(crate) file_start: &'a mut [u64],
    pub(crate) file_len: &'a mut [u64],
    pub(crate) sub_start: &'a mut [u64],
    pub(crate) sub_len: &'a mut [u64],
    pub(crate) cursor: &'a mut [u64],
    pub(crate) file_owner: &'a mut [u64],
    pub(crate) sub_owner: &'a mut [u64],
}

fn dir_bound(files: &[FileMeta<'_>]) -> usize {
    files.iter().fold(1_usize, |bound, file| {
        bound.saturating_add(file.path.matches('/').count())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_rejects_an_undersized_arena() {
        // ARRANGE
        let files = &[FileMeta::new("a/b/c", 1)];
        let needed = Scratch::words_for(files);
        let provided = needed.saturating_sub(1);
        let mut words = vec![0_u64; provided];

        // ACT
        let result = Scratch::new(&mut words).split(files);

        // ASSERT
        assert!(
            matches!(
                result,
                Err(FatError::ScratchTooSmall { needed: short, provided: given })
                    if short == needed && given == provided
            ),
            "an undersized arena must be rejected with the exact word counts"
        );
    }
}
