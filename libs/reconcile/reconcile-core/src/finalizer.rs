//! Fixed-capacity set of finalizer names.

use crate::bounded;

/// Bounded set of finalizer names.
pub type Set = bounded::Set<&'static str, 8>;

impl Set {
    /// Returns whether the set holds the given finalizer name.
    #[must_use = "the caller needs the membership answer"]
    pub fn contains(&self, name: &str) -> bool {
        self.iter().any(|entry| *entry == name)
    }
}
