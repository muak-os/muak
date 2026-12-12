//! Fixed-capacity set of finalizer names.

use crate::bounded::InsertError;

/// Bounded set of finalizer names.
#[derive(Clone, Copy, Debug, Default)]
pub struct Set {
    entries: [Option<&'static str>; Set::CAPACITY],
}

impl Set {
    /// Maximum number of finalizers a resource can hold.
    pub const CAPACITY: usize = 8;

    /// Inserts a finalizer name.
    ///
    /// # Errors
    ///
    /// Returns [`InsertError::Duplicate`] when the name is already present and [`InsertError::Full`] when the set has no free slot.
    pub fn insert(&mut self, name: &'static str) -> Result<(), InsertError> {
        if self.contains(name) {
            return Err(InsertError::Duplicate);
        }

        let Some(slot) = self.entries.iter_mut().find(|slot| slot.is_none()) else {
            return Err(InsertError::Full);
        };
        *slot = Some(name);

        Ok(())
    }

    /// Removes a finalizer name, returning whether it was present.
    pub fn remove(&mut self, name: &'static str) -> bool {
        let Some(slot) = self
            .entries
            .iter_mut()
            .find(|slot| slot.as_deref() == Some(name))
        else {
            return false;
        };
        *slot = None;

        true
    }

    /// Returns whether the set holds the given finalizer name.
    #[must_use = "the caller needs the membership answer"]
    pub fn contains(&self, name: &str) -> bool {
        self.iter().any(|entry| entry == name)
    }

    /// Iterates over the stored finalizer names.
    pub fn iter(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.entries.iter().filter_map(|slot| *slot)
    }

    /// Returns whether the set is empty.
    #[must_use = "the caller needs the emptiness answer"]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the number of stored finalizer names.
    #[must_use = "the caller needs the count"]
    pub fn len(&self) -> usize {
        self.iter().count()
    }

    /// Returns whether the set is at capacity.
    #[must_use = "the caller needs the fullness answer"]
    pub fn is_full(&self) -> bool {
        self.entries.iter().all(Option::is_some)
    }
}

impl PartialEq for Set {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().all(|name| other.contains(name))
    }
}

impl Eq for Set {}
