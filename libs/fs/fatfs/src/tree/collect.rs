//! Sorted directory index construction.

use core::cmp::Ordering;

use super::DirIndex;
use crate::arena::Views;
use crate::types::FileMeta;

impl<'s> DirIndex<'s> {
    /// Builds the index over `files`, writing it into the caller-provided views.
    pub(crate) fn collect(files: &[FileMeta<'_>], views: Views<'s>) -> Self {
        let Views {
            dir_file,
            parent,
            file_start,
            file_len,
            sub_start,
            sub_len,
            cursor,
            file_owner,
            sub_owner,
        } = views;

        let mut appended = 0_usize;
        append_ancestors(files, dir_file, &mut appended);
        debug_assert_eq!(appended, dir_file.len(), "dir_bound must be exact");

        dir_file.sort_unstable_by(|left, right| compare(files, *left, *right));
        let len = dedupe(files, dir_file, appended);
        debug_assert_eq!(resolve(files, at(dir_file, 0)), "", "the root sorts first");

        zero(file_len, len);
        for file in files {
            let dir = locate(files, dir_file, len, Self::parent_path(file.path)).unwrap_or(0);
            bump(file_len, dir);
        }
        prefix_sum(file_len, file_start, len);
        zero(cursor, len);
        for (file_index, file) in files.iter().enumerate() {
            let dir = locate(files, dir_file, len, Self::parent_path(file.path)).unwrap_or(0);
            let owner = u64::try_from(file_index).unwrap_or(u64::MAX);
            place(file_owner, file_start, cursor, dir, owner);
        }

        zero(sub_len, len);
        zero(cursor, len);
        set_word(parent, 0, 0);
        for index in 1..len {
            let path = resolve(files, at(dir_file, index));
            let up = locate(files, dir_file, len, Self::parent_path(path)).unwrap_or(0);
            set_word(parent, index, u64::try_from(up).unwrap_or(u64::MAX));
            bump(sub_len, up);
        }
        prefix_sum(sub_len, sub_start, len);
        for index in 1..len {
            let up = at(parent, index);
            let up = usize::try_from(up).unwrap_or(usize::MAX);
            let child = u64::try_from(index).unwrap_or(u64::MAX);
            place(sub_owner, sub_start, cursor, up, child);
        }

        Self {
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
            len,
        }
    }
}

fn locate(files: &[FileMeta<'_>], dir_file: &[u64], len: usize, path: &str) -> Option<usize> {
    let mut low = 0_usize;
    let mut high = len;
    while low < high {
        // `low` and `high` stay inside the sorted slice bounds.
        let mid = low.saturating_add(high.saturating_sub(low).saturating_div(2));
        let other = resolve(files, at(dir_file, mid));
        match (path.len(), path).cmp(&(other.len(), other)) {
            Ordering::Less => high = mid,
            Ordering::Greater => low = mid.saturating_add(1),
            Ordering::Equal => return Some(mid),
        }
    }

    None
}

fn append_ancestors(files: &[FileMeta<'_>], dir_file: &mut [u64], appended: &mut usize) {
    push_word(dir_file, appended, pack(0, 0));
    for (file_index, file) in files.iter().enumerate() {
        let mut remaining = file.path;
        while let Some(slash) = remaining.rfind('/') {
            remaining = remaining.get(..slash).unwrap_or("");
            push_word(dir_file, appended, pack(file_index, remaining.len()));
        }
    }
}

fn dedupe(files: &[FileMeta<'_>], dir_file: &mut [u64], appended: usize) -> usize {
    let mut unique = 0_usize;
    for read in 0..appended {
        let candidate = at(dir_file, read);
        let previous = at(dir_file, unique.saturating_sub(1));
        let duplicate = unique != 0 && compare(files, candidate, previous) == Ordering::Equal;
        if !duplicate {
            set_word(dir_file, unique, candidate);
            match unique.checked_add(1) {
                Some(next) => unique = next,
                None => break,
            }
        }
    }

    unique
}

fn compare(files: &[FileMeta<'_>], left: u64, right: u64) -> Ordering {
    let left = resolve(files, left);
    let right = resolve(files, right);

    (left.len(), left).cmp(&(right.len(), right))
}

fn resolve<'f>(files: &'f [FileMeta<'f>], word: u64) -> &'f str {
    files
        .get(unpack_file(word))
        .and_then(|file| file.path.get(..unpack_prefix(word)))
        .unwrap_or("")
}

fn pack(file: usize, prefix: usize) -> u64 {
    debug_assert!(
        file <= usize::try_from(u32::MAX).unwrap_or(usize::MAX),
        "a file index must fit in the packed word"
    );
    debug_assert!(
        prefix <= usize::try_from(u32::MAX).unwrap_or(usize::MAX),
        "a path prefix must fit in the packed word"
    );
    let file = u64::try_from(file).unwrap_or(u64::MAX) & 0xFFFF_FFFF;
    let prefix = u64::try_from(prefix).unwrap_or(u64::MAX) & 0xFFFF_FFFF;
    (file << 32) | prefix
}

pub(super) fn unpack_file(word: u64) -> usize {
    usize::try_from(word >> 32).unwrap_or(usize::MAX)
}

pub(super) fn unpack_prefix(word: u64) -> usize {
    usize::try_from(word & 0xFFFF_FFFF).unwrap_or(usize::MAX)
}

fn push_word(words: &mut [u64], len: &mut usize, value: u64) {
    set_word(words, *len, value);
    if let Some(next) = len.checked_add(1) {
        *len = next;
    }
}

fn prefix_sum(lengths: &[u64], starts: &mut [u64], len: usize) {
    let mut running = 0_u64;
    for index in 0..len {
        set_word(starts, index, running);
        // Counts come from the arena's slice lengths, so the sum stays bounded.
        running = running.saturating_add(at(lengths, index));
    }
}

fn place(owners: &mut [u64], starts: &[u64], cursor: &mut [u64], dir: usize, value: u64) {
    let start = at(starts, dir);
    let offset = at(cursor, dir);
    let Some(index) = start
        .checked_add(offset)
        .and_then(|index| usize::try_from(index).ok())
    else {
        return;
    };
    set_word(owners, index, value);
    if let Some(slot) = cursor.get_mut(dir)
        && let Some(next) = offset.checked_add(1)
    {
        *slot = next;
    }
}

fn zero(words: &mut [u64], len: usize) {
    for slot in words.iter_mut().take(len) {
        *slot = 0;
    }
}

fn bump(counts: &mut [u64], index: usize) {
    if let Some(slot) = counts.get_mut(index)
        && let Some(next) = slot.checked_add(1)
    {
        *slot = next;
    }
}

fn set_word(words: &mut [u64], index: usize, value: u64) {
    if let Some(slot) = words.get_mut(index) {
        *slot = value;
    }
}

fn at(words: &[u64], index: usize) -> u64 {
    words.get(index).copied().unwrap_or(0)
}
