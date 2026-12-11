//! RAII guard that releases a processed key.

use core::hash::Hash;

use crate::jobs::WorkQueue;

/// Exclusive permission to process one key.
///
/// Dropping the ticket releases the key back to the queue, so a forgotten
/// `done` is impossible through the public API.
#[derive(Debug)]
#[must_use = "hold the ticket while the key is processed"]
pub struct Ticket<'a, K: Clone + Eq + Hash + Ord> {
    queue: &'a WorkQueue<K>,
    key: K,
}

impl<'a, K: Clone + Eq + Hash + Ord> Ticket<'a, K> {
    /// Builds a ticket that releases `key` on drop.
    pub(crate) const fn new(queue: &'a WorkQueue<K>, key: K) -> Self {
        Self { queue, key }
    }

    /// Returns the key this ticket grants access to.
    #[must_use = "callers need the key value"]
    pub const fn key(&self) -> &K {
        &self.key
    }
}

impl<K: Clone + Eq + Hash + Ord> Drop for Ticket<'_, K> {
    fn drop(&mut self) {
        self.queue.done(&self.key);
    }
}
