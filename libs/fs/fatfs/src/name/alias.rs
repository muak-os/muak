//! Arena-backed allocation and lookup of unique 8.3 aliases.

use crate::error::{FatError, Result};
use crate::name::short;
use crate::tree::DirIndex;
use crate::types::FileMeta;

/// Number of `u64` words one 8.3 alias occupies.
const ALIAS_WORDS: usize = 2;
/// Highest numeric tail the allocator tries before giving up.
const MAX_TAIL: u32 = 999_999;

/// Read-only view of every directory's aliases in the arena.
#[derive(Debug)]
pub(crate) struct Aliases<'a> {
    names: &'a [u64],
    starts: &'a [u64],
}

impl<'a> Aliases<'a> {
    /// Wraps alias slots and their per-directory prefix sums.
    pub(crate) const fn new(names: &'a [u64], starts: &'a [u64]) -> Self {
        Self { names, starts }
    }

    /// Aliases of one directory, in directory entry order.
    pub(crate) fn for_dir(
        &self,
        dir_index: usize,
    ) -> impl Iterator<Item = [u8; short::NAME_LEN]> + '_ {
        let start = bound(self.starts, dir_index);
        let end = bound(self.starts, dir_index.saturating_add(1));
        (start..end).map(move |index| load(slot(self.names, index)))
    }
}

/// Allocates the unique 8.3 aliases of one directory into an arena region.
pub(crate) struct AliasAllocator<'a> {
    slots: &'a mut [u64],
    sorted: &'a mut [u64],
    filled: usize,
}

impl<'a> AliasAllocator<'a> {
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
            self.filled < self.slots.len().saturating_div(ALIAS_WORDS)
                && self.filled < self.sorted.len().saturating_div(ALIAS_WORDS),
            "the alias regions must hold one slot per directory entry"
        );
        let index = self.filled;
        if let Some(slot) = slot_mut(self.slots, index) {
            store(slot, &alias);
        }

        let at = position(self.sorted, self.filled, &alias);
        let start = at.saturating_mul(ALIAS_WORDS);
        let end = self.filled.saturating_mul(ALIAS_WORDS);
        let source_len = end.saturating_sub(start);
        if let Some(region) = self.sorted.get_mut(start..end.saturating_add(ALIAS_WORDS)) {
            region.copy_within(..source_len, ALIAS_WORDS);
        }
        if let Some(slot) = slot_mut(self.sorted, at) {
            store(slot, &alias);
        }
        self.filled = self.filled.saturating_add(1);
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
        total = total.saturating_add(tree.entries(files, dir_index).count());
        if let Some(slot) = starts.get_mut(dir_index.saturating_add(1)) {
            *slot = u64::try_from(total).unwrap_or(u64::MAX);
        }
    }
    if let Some(tail) = starts.get_mut(tree.len().saturating_add(1)..) {
        tail.fill(0);
    }

    for dir_index in 0..tree.len() {
        let start = bound(starts, dir_index);
        let end = bound(starts, dir_index.saturating_add(1));
        let region = names
            .get_mut(start.saturating_mul(2)..end.saturating_mul(2))
            .unwrap_or_default();
        let mut allocator = AliasAllocator::new(region, &mut *sorted);
        for (name, _) in tree.entries(files, dir_index) {
            allocator.assign(name)?;
        }
    }

    Ok(Aliases::new(names, starts))
}

/// Prefix sum of one directory boundary, or zero when `index` is out of range.
pub(crate) fn bound(starts: &[u64], index: usize) -> usize {
    starts
        .get(index)
        .copied()
        .map_or(0, |word| usize::try_from(word).unwrap_or(0))
}

fn position(sorted: &[u64], filled: usize, alias: &[u8; short::NAME_LEN]) -> usize {
    let mut low = 0_usize;
    let mut high = filled;
    while low < high {
        let mid = low.saturating_add(high.saturating_sub(low).saturating_div(2));
        if load(slot(sorted, mid)) < *alias {
            low = mid.saturating_add(1);
        } else {
            high = mid;
        }
    }
    low
}

fn slot(slots: &[u64], index: usize) -> &[u64] {
    let at = index.saturating_mul(ALIAS_WORDS);
    slots.get(at..at.saturating_add(ALIAS_WORDS)).unwrap_or(&[])
}

fn slot_mut(slots: &mut [u64], index: usize) -> Option<&mut [u64]> {
    let at = index.saturating_mul(ALIAS_WORDS);

    slots.get_mut(at..at.saturating_add(ALIAS_WORDS))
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

fn load(slot: &[u64]) -> [u8; short::NAME_LEN] {
    let low = u64::to_le_bytes(slot.first().copied().unwrap_or(0));
    let high = u64::to_le_bytes(slot.get(1).copied().unwrap_or(0));
    let mut alias = [0_u8; short::NAME_LEN];
    for (dest, &byte) in alias.iter_mut().zip(low.iter().chain(high.iter())) {
        *dest = byte;
    }

    alias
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
        let mut words = [u64::MAX; ALIAS_WORDS];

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
        let mut words = [0_u64; 2 * ALIAS_WORDS];
        let mut sorted = [u64::MAX; 2 * ALIAS_WORDS];
        let mut allocator = AliasAllocator::new(&mut words, &mut sorted);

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
        let mut words = [0_u64; 4 * ALIAS_WORDS];
        let mut sorted = [0_u64; 4 * ALIAS_WORDS];
        let mut allocator = AliasAllocator::new(&mut words, &mut sorted);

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
                !aliases[index.saturating_add(1)..].contains(alias),
                "every alias must be distinct"
            );
        }
    }
}
