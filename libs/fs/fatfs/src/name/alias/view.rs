//! Read-only alias view and lookup helpers over arena slots.

use crate::name::short;

/// Number of `u64` words one 8.3 alias occupies.
const WORDS: usize = 2;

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
        let end = dir_index
            .checked_add(1)
            .map_or(0, |next| bound(self.starts, next));

        (start..end).map(move |index| load(slot(self.names, index)))
    }
}

/// Prefix sum of one directory boundary, or zero when `index` is out of range.
pub(crate) fn bound(starts: &[u64], index: usize) -> usize {
    starts
        .get(index)
        .copied()
        .map_or(0, |word| usize::try_from(word).unwrap_or(0))
}

pub(crate) fn slot(slots: &[u64], index: usize) -> &[u64] {
    let Some(at) = index.checked_mul(WORDS) else {
        return &[];
    };
    let Some(end) = at.checked_add(WORDS) else {
        return &[];
    };

    slots.get(at..end).unwrap_or(&[])
}

pub(crate) fn load(slot: &[u64]) -> [u8; short::NAME_LEN] {
    let low = u64::to_le_bytes(slot.first().copied().unwrap_or(0));
    let high = u64::to_le_bytes(slot.get(1).copied().unwrap_or(0));
    let mut alias = [0_u8; short::NAME_LEN];
    for (dest, &byte) in alias.iter_mut().zip(low.iter().chain(high.iter())) {
        *dest = byte;
    }

    alias
}
