//! Fixed-capacity keyed set and the error its insertions return.

use core::fmt;

/// Element that can be stored in a [`Set`], deduplicated on its key.
pub trait Entry {
    /// Key that identifies the entry inside the set.
    type Key;

    /// Returns the key the entry is stored under.
    fn key(&self) -> Self::Key;
}

impl Entry for &'static str {
    type Key = Self;

    fn key(&self) -> Self::Key {
        *self
    }
}

/// Set of at most `N` entries deduplicated on the key of each entry.
#[derive(Clone, Copy, Debug)]
pub struct Set<T, const N: usize> {
    entries: [Option<T>; N],
}

impl<T, const N: usize> Default for Set<T, N> {
    fn default() -> Self {
        Self {
            entries: [const { None }; N],
        }
    }
}

impl<T, const N: usize> Set<T, N> {
    /// Maximum number of entries the set can hold.
    pub const CAPACITY: usize = N;

    /// Iterates over the stored entries.
    pub fn iter(&self) -> impl Iterator<Item = &T> + '_ {
        self.entries.iter().filter_map(Option::as_ref)
    }

    /// Returns whether the set is empty.
    #[must_use = "the caller needs the emptiness answer"]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the number of stored entries.
    #[must_use = "the caller needs the count"]
    pub fn len(&self) -> usize {
        self.iter().count()
    }

    /// Returns whether the set is at capacity.
    #[must_use = "the caller needs the fullness answer"]
    pub fn is_full(&self) -> bool {
        self.entries.iter().all(Option::is_some)
    }

    /// Stores an entry in the first free slot.
    fn push(&mut self, entry: T) -> Result<(), InsertError> {
        let Some(slot) = self.entries.iter_mut().find(|slot| slot.is_none()) else {
            return Err(InsertError::Full);
        };
        *slot = Some(entry);

        Ok(())
    }
}

impl<T, const N: usize> Set<T, N>
where
    T: Entry,
    T::Key: PartialEq,
{
    /// Returns the entry stored under the given key.
    #[must_use = "the caller needs the entry"]
    pub fn get(&self, key: T::Key) -> Option<&T> {
        self.iter().find(move |entry| entry.key() == key)
    }

    /// Returns whether the set holds an entry under the given key.
    #[must_use = "the caller needs the membership answer"]
    pub(crate) fn has(&self, key: T::Key) -> bool {
        self.get(key).is_some()
    }

    /// Inserts an entry.
    ///
    /// # Errors
    ///
    /// Returns [`InsertError::Duplicate`] when an entry with the same key is present and [`InsertError::Full`] when the set has no free slot.
    pub fn insert(&mut self, entry: T) -> Result<(), InsertError> {
        if self.has(entry.key()) {
            return Err(InsertError::Duplicate);
        }

        self.push(entry)
    }

    /// Inserts an entry, letting `merge` replace the entry stored under the same key.
    ///
    /// # Errors
    ///
    /// Returns [`InsertError::Full`] when the key is new and the set has no free slot.
    pub fn upsert<F>(&mut self, entry: T, merge: F) -> Result<(), InsertError>
    where
        F: FnOnce(&T, T) -> T,
    {
        if let Some(stored) = self.get_mut(entry.key()) {
            let replacement = merge(stored, entry);
            *stored = replacement;

            return Ok(());
        }

        self.push(entry)
    }

    /// Removes the entry stored under the given key, returning whether it was present.
    pub fn remove(&mut self, key: T::Key) -> bool {
        let Some(slot) = self
            .entries
            .iter_mut()
            .find(move |slot| slot.as_ref().is_some_and(|entry| entry.key() == key))
        else {
            return false;
        };
        *slot = None;

        true
    }

    /// Returns the entry stored under the given key mutably.
    fn get_mut(&mut self, key: T::Key) -> Option<&mut T> {
        self.entries
            .iter_mut()
            .filter_map(Option::as_mut)
            .find(move |entry| entry.key() == key)
    }
}

impl<T, const N: usize> PartialEq for Set<T, N>
where
    T: Entry + PartialEq,
    T::Key: PartialEq,
{
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|entry| other.get(entry.key()) == Some(entry))
    }
}

impl<T, const N: usize> Eq for Set<T, N>
where
    T: Entry + Eq,
    T::Key: PartialEq,
{
}

/// Why an insertion into a bounded set failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertError {
    /// An entry with the same key is already present.
    Duplicate,
    /// The set has no free slot.
    Full,
}

impl fmt::Display for InsertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Duplicate => f.write_str("entry already present"),
            Self::Full => f.write_str("set is full"),
        }
    }
}

impl core::error::Error for InsertError {}
