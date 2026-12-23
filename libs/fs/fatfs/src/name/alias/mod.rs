//! Arena-backed allocation and lookup of unique 8.3 aliases.

mod view;

pub(crate) use self::view::{Aliases, bound};
use self::view::{load, slot};
use crate::error::{FatError, Result};
use crate::name::short;
use crate::tree::DirIndex;
use crate::types::FileMeta;

// Number of `u64` words one 8.3 alias occupies.
const WORDS: usize = 2;
// Highest numeric tail the allocator tries before giving up.
const MAX_TAIL: u32 = 999_999;

/// Allocates the unique 8.3 aliases of one directory into an arena region.
pub(crate) struct Allocator<'a> {
    slots: &'a mut [u64],
    sorted: &'a mut [u64],
    filled: usize,
}

impl<'a> Allocator<'a> {
    /// Creates an allocator over an empty `slots` region holding `slots.len() / 2` aliases and a
    /// reusable `sorted` scratch region of the same capacity.
    pub(crate) const fn new(slots: &'a mut [u64], sorted: &'a mut [u64]) -> Self {
        Self {
            slots,
            sorted,
            filled: 0,
        }
    }

    /// Returns the 8.3 alias of `name`, adding a numeric tail when required.
    ///
    /// # Errors
    ///
    /// Returns [`FatError::NoAlias`] when every numeric tail is already taken.
    pub(crate) fn assign(&mut self, name: &str) -> Result<[u8; short::NAME_LEN]> {
        let normalized = short::Normalized::new(name);
        let identity = normalized.identity().and_then(|alias| self.take(alias));
        if let Some(alias) = identity {
            return Ok(alias);
        }
        let candidate = (1..=MAX_TAIL)
            .map(|tail| normalized.tailed(tail))
            .find(|alias| !self.contains(alias))
            .ok_or(FatError::NoAlias)?;
        self.push(candidate);

        Ok(candidate)
    }

    fn contains(&self, alias: &[u8; short::NAME_LEN]) -> bool {
        let at = position(self.sorted, self.filled, alias);

        at < self.filled && load(slot(self.sorted, at)) == *alias
    }

    fn take(&mut self, alias: [u8; short::NAME_LEN]) -> Option<[u8; short::NAME_LEN]> {
        if self.contains(&alias) {
            return None;
        }
        self.push(alias);

        Some(alias)
    }

    fn push(&mut self, alias: [u8; short::NAME_LEN]) {
        debug_assert!(
            self.filled < self.slots.len().div_euclid(WORDS)
                && self.filled < self.sorted.len().div_euclid(WORDS),
            "the alias regions must hold one slot per directory entry"
        );
        let Some(next_filled) = self.filled.checked_add(1) else {
            return;
        };
        let index = self.filled;
        if let Some(slot) = slot_mut(self.slots, index) {
            store(slot, &alias);
        }

        let at = position(self.sorted, self.filled, &alias);
        let Some(start) = at.checked_mul(WORDS) else {
            return;
        };
        let Some(end) = self.filled.checked_mul(WORDS) else {
            return;
        };
        let Some(source_len) = end.checked_sub(start) else {
            return;
        };
        if let Some(region) = end
            .checked_add(WORDS)
            .and_then(|region_end| self.sorted.get_mut(start..region_end))
        {
            region.copy_within(..source_len, WORDS);
        }
        if let Some(slot) = slot_mut(self.sorted, at) {
            store(slot, &alias);
        }
        self.filled = next_filled;
    }
}

/// Assigns every directory's aliases into the arena regions described by `starts`.
///
/// # Errors
///
/// Returns [`FatError::NoAlias`] when a directory entry cannot be named.
pub(crate) fn assign<'a, 's>(
    files: &'a [FileMeta<'a>],
    tree: &DirIndex<'_>,
    names: &'s mut [u64],
    starts: &'s mut [u64],
    sorted: &mut [u64],
) -> Result<Aliases<'s>> {
    let mut total = 0_usize;
    if let Some(first) = starts.first_mut() {
        *first = 0;
    }
    for dir_index in 0..tree.len() {
        let entries = tree.entries(files, dir_index).count();
        total = total
            .checked_add(entries)
            .ok_or_else(|| capacity_error(names.len()))?;
        let next = dir_index
            .checked_add(1)
            .ok_or_else(|| capacity_error(names.len()))?;
        if let Some(slot) = starts.get_mut(next) {
            *slot = u64::try_from(total).unwrap_or(u64::MAX);
        }
    }
    let tail_start = tree
        .len()
        .checked_add(1)
        .ok_or_else(|| capacity_error(names.len()))?;
    if let Some(tail) = starts.get_mut(tail_start..) {
        tail.fill(0);
    }

    for dir_index in 0..tree.len() {
        let start = bound(starts, dir_index);
        let end = dir_index
            .checked_add(1)
            .map_or(0, |next| bound(starts, next));
        let start_words = start
            .checked_mul(2)
            .ok_or_else(|| capacity_error(names.len()))?;
        let end_words = end
            .checked_mul(2)
            .ok_or_else(|| capacity_error(names.len()))?;
        let region = names.get_mut(start_words..end_words).unwrap_or_default();
        let mut allocator = Allocator::new(region, &mut *sorted);
        for (name, _) in tree.entries(files, dir_index) {
            allocator.assign(name)?;
        }
    }

    Ok(Aliases::new(names, starts))
}

const fn capacity_error(provided: usize) -> FatError {
    FatError::ScratchTooSmall {
        needed: usize::MAX,
        provided,
    }
}

fn position(sorted: &[u64], filled: usize, alias: &[u8; short::NAME_LEN]) -> usize {
    let mut low = 0_usize;
    let mut high = filled;
    while low < high {
        let mid = low
            .checked_add(high.saturating_sub(low).div_euclid(2))
            .unwrap_or(high);
        if load(slot(sorted, mid)) < *alias {
            low = mid.checked_add(1).unwrap_or(high);
        } else {
            high = mid;
        }
    }

    low
}

fn slot_mut(slots: &mut [u64], index: usize) -> Option<&mut [u64]> {
    let at = index.checked_mul(WORDS)?;
    let end = at.checked_add(WORDS)?;

    slots.get_mut(at..end)
}

fn store(slot: &mut [u64], alias: &[u8; short::NAME_LEN]) {
    let mut low = [0_u8; 8];
    let mut high = [0_u8; 8];
    for (dest, &byte) in low.iter_mut().zip(alias) {
        *dest = byte;
    }
    for (dest, &byte) in high.iter_mut().zip(alias.iter().skip(8)) {
        *dest = byte;
    }
    if let Some(word) = slot.first_mut() {
        *word = u64::from_le_bytes(low);
    }
    if let Some(word) = slot.get_mut(1) {
        *word = u64::from_le_bytes(high);
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn codec_round_trips_nul_and_ff_bytes() {
        // ARRANGE
        let alias = *b"A\x00\xFFB      C";
        let mut words = [u64::MAX; WORDS];

        // ACT
        store(&mut words, &alias);
        let loaded = load(&words);

        // ASSERT
        assert_eq!(loaded, alias, "the codec must preserve every byte");
    }

    #[test]
    fn colliding_names_get_sequential_tails() {
        // ARRANGE
        let names = ["bcm2711-rpi-4-b.dtb", "bcm2711-rpi-4-b-plus.dtb"];
        let mut words = [0_u64; 2 * WORDS];
        let mut sorted = [u64::MAX; 2 * WORDS];
        let mut allocator = Allocator::new(&mut words, &mut sorted);

        // ACT
        let first = allocator
            .assign(names[0])
            .expect("the first alias must fit");
        let second = allocator
            .assign(names[1])
            .expect("the second alias must fit");

        // ASSERT
        assert_eq!(first, *b"BCM271~1DTB");
        assert_eq!(second, *b"BCM271~2DTB");
    }

    #[test]
    fn sorted_insertion_shifts_slots_for_binary_search() {
        // ARRANGE
        let names = [
            "ZZZZZZ~1.TXT",
            "AAAAAA~1.TXT",
            "MMMMMM~1.TXT",
            "AAAAAA-long-name.txt",
        ];
        let mut words = [0_u64; 4 * WORDS];
        let mut sorted = [0_u64; 4 * WORDS];
        let mut allocator = Allocator::new(&mut words, &mut sorted);

        // ACT
        let aliases: Vec<[u8; short::NAME_LEN]> = names
            .iter()
            .map(|name| allocator.assign(name).expect("alias must be assigned"))
            .collect();

        // ASSERT
        assert_eq!(aliases[0], *b"ZZZZZZ~1TXT");
        assert_eq!(aliases[1], *b"AAAAAA~1TXT");
        assert_eq!(aliases[2], *b"MMMMMM~1TXT");
        assert_eq!(aliases[3], *b"AAAAAA~2TXT");
        for (index, alias) in aliases.iter().enumerate() {
            assert!(
                !aliases[index.checked_add(1).expect("next alias index fits")..].contains(alias),
                "every alias must be distinct"
            );
        }
    }
}
