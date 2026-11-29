//! Sorted directory index construction.

use core::cmp::Ordering;

use super::DirIndex;
use crate::arena::Views;
use crate::types::FileMeta;

impl<'s> DirIndex<'s> {
    /// Builds the index over `files`, writing it into the caller-provided views.
    ///
    /// The views must come from splitting the arena sized by
    /// [`Scratch::words_for`](crate::arena::Scratch::words_for) with this
    /// same `files` slice, because the index resolves directory names through it. Source paths
    /// are expected to be relative: a leading `/` still yields a single root, because `""` is
    /// deduped.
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

        let mut len = 1;
        set_word(dir_file, 0, 0);
        set_word(dir_file, 1, 0);
        for (file_index, file) in files.iter().enumerate() {
            register_ancestors(files, dir_file, &mut len, file_index, file.path);
        }
        debug_assert!(
            len <= dir_file.len().saturating_div(2),
            "the directory index overflows its arena"
        );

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
            let path = entry_path(files, dir_file, index);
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

fn locate(
    files: &[FileMeta<'_>],
    dir_file: &[u64],
    len: usize,
    path: &str,
) -> Result<usize, usize> {
    let mut low = 0_usize;
    let mut high = len;
    while low < high {
        let mid = low.saturating_add(high.saturating_sub(low).saturating_div(2));
        let other = entry_path(files, dir_file, mid);
        match (path.len(), path).cmp(&(other.len(), other)) {
            Ordering::Less => high = mid,
            Ordering::Greater => low = mid.saturating_add(1),
            Ordering::Equal => return Ok(mid),
        }
    }

    Err(low)
}

// The sorted insert is O(d) memmove per ancestor, which is quadratic in directory count but
// irrelevant for ESP-sized inputs (tens to hundreds of files).
fn register_ancestors(
    files: &[FileMeta<'_>],
    dir_file: &mut [u64],
    len: &mut usize,
    file_index: usize,
    path: &str,
) {
    let mut remaining = path;
    while let Some(slash) = remaining.rfind('/') {
        remaining = remaining.get(..slash).unwrap_or("");
        if let Err(position) = locate(files, dir_file, *len, remaining) {
            let owner = u64::try_from(file_index).unwrap_or(u64::MAX);
            let prefix = u64::try_from(remaining.len()).unwrap_or(u64::MAX);
            insert(dir_file, position, *len, owner, prefix);
            *len = len.saturating_add(1);
        }
    }
}

fn entry_path<'f>(files: &'f [FileMeta<'f>], dir_file: &[u64], index: usize) -> &'f str {
    let pair = index.saturating_mul(2);
    let file_index = usize::try_from(at(dir_file, pair)).unwrap_or(usize::MAX);
    let prefix = usize::try_from(at(dir_file, pair.saturating_add(1))).unwrap_or(usize::MAX);

    files
        .get(file_index)
        .and_then(|file| file.path.get(..prefix))
        .unwrap_or("")
}

fn insert(dir_file: &mut [u64], position: usize, len: usize, file_index: u64, prefix: u64) {
    let from = position.saturating_mul(2);
    let to = len.saturating_mul(2);
    debug_assert!(
        to.saturating_add(2) <= dir_file.len(),
        "the directory index overflows its arena"
    );
    dir_file.copy_within(from..to, from.saturating_add(2));
    set_word(dir_file, from, file_index);
    set_word(dir_file, from.saturating_add(1), prefix);
}

fn prefix_sum(lengths: &[u64], starts: &mut [u64], len: usize) {
    let mut running = 0_u64;
    for index in 0..len {
        set_word(starts, index, running);
        running = running.saturating_add(at(lengths, index));
    }
}

fn place(owners: &mut [u64], starts: &[u64], cursor: &mut [u64], dir: usize, value: u64) {
    let start = at(starts, dir);
    let offset = at(cursor, dir);
    let index = usize::try_from(start.saturating_add(offset)).unwrap_or(usize::MAX);
    set_word(owners, index, value);
    if let Some(slot) = cursor.get_mut(dir) {
        *slot = offset.saturating_add(1);
    }
}

fn zero(words: &mut [u64], len: usize) {
    for slot in words.iter_mut().take(len) {
        *slot = 0;
    }
}

fn bump(counts: &mut [u64], index: usize) {
    if let Some(slot) = counts.get_mut(index) {
        *slot = slot.saturating_add(1);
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
