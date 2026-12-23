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
    /// A bound that would overflow saturates to `usize::MAX` so `split` rejects
    /// any caller-provided scratch as too small.
    #[must_use = "the returned size determines the arena length"]
    pub fn words_for(files: &[FileMeta<'_>]) -> usize {
        let dirs = dir_bound(files);
        let files = files.len();

        dirs.saturating_mul(15)
            .saturating_add(files.saturating_mul(7))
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

        let alias_starts_len = dirs
            .checked_add(1)
            .ok_or(FatError::ScratchTooSmall { needed, provided })?;
        let alias_names_len = dirs
            .checked_add(files.len())
            .and_then(|count| count.checked_mul(2))
            .ok_or(FatError::ScratchTooSmall { needed, provided })?;
        let (dir_file, rest) = self.words.split_at_mut(dirs);
        let (parent, rest) = rest.split_at_mut(dirs);
        let (file_start, rest) = rest.split_at_mut(dirs);
        let (file_len, rest) = rest.split_at_mut(dirs);
        let (sub_start, rest) = rest.split_at_mut(dirs);
        let (sub_len, rest) = rest.split_at_mut(dirs);
        let (cursor, rest) = rest.split_at_mut(dirs);
        let (sub_owner, rest) = rest.split_at_mut(dirs);
        let (file_owner, rest) = rest.split_at_mut(files.len());
        let (alias_starts, rest) = rest.split_at_mut(alias_starts_len);
        let (alias_names, rest) = rest.split_at_mut(alias_names_len);
        let (alias_sorted, rest) = rest.split_at_mut(alias_names_len);
        let (dir_starts, rest) = rest.split_at_mut(dirs);
        let (dir_counts, rest) = rest.split_at_mut(dirs);
        let (file_starts, rest) = rest.split_at_mut(files.len());
        let (file_counts, _) = rest.split_at_mut(files.len());

        let total = [
            dirs.checked_mul(8),
            Some(files.len()),
            Some(alias_starts.len()),
            Some(alias_names.len()),
            Some(alias_sorted.len()),
            Some(dir_starts.len()),
            Some(dir_counts.len()),
            Some(file_starts.len()),
            Some(file_counts.len()),
        ]
        .into_iter()
        .try_fold(0_usize, |total, item| total.checked_add(item?));
        debug_assert_eq!(
            total,
            Some(needed),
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
            alias_sorted,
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
    pub(crate) alias_sorted: &'a mut [u64],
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
        // Saturating to `usize::MAX` keeps the scratch bound larger than any slice.
        bound.saturating_add(file.path.matches('/').count())
    })
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec;

    use super::*;

    #[test]
    fn split_rejects_an_undersized_arena() {
        // ARRANGE
        let files = &[FileMeta::new("a/b/c", 1)];
        let needed = Scratch::words_for(files);
        let provided = needed.checked_sub(1).expect("at least one word is needed");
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
