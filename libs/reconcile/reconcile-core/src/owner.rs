//! Fixed-capacity set of owner references.

use crate::bounded::InsertError;
use crate::key::{Kind, Name};
use crate::meta::Uid;

/// Reference from an owned resource to one of its owners.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ref {
    /// Identifier of the owning resource.
    pub uid: Uid,
    /// Kind of the owning resource.
    pub kind: Kind,
    /// Name of the owning resource.
    pub name: Name,
}

/// Bounded set of owner references keyed by [`Uid`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Set {
    entries: [Option<Ref>; Set::CAPACITY],
}

impl Set {
    /// Maximum number of owner references a resource can hold.
    pub const CAPACITY: usize = 4;

    /// Inserts an owner reference.
    ///
    /// # Errors
    ///
    /// Returns [`InsertError::Duplicate`] when the owner is already present and [`InsertError::Full`] when the set has no free slot.
    pub fn insert(&mut self, owner: Ref) -> Result<(), InsertError> {
        if self.contains(owner.uid) {
            return Err(InsertError::Duplicate);
        }

        let Some(slot) = self.entries.iter_mut().find(|slot| slot.is_none()) else {
            return Err(InsertError::Full);
        };
        *slot = Some(owner);

        Ok(())
    }

    /// Removes the owner reference with the given identifier.
    pub fn remove(&mut self, uid: Uid) -> bool {
        let Some(slot) = self
            .entries
            .iter_mut()
            .find(|slot| slot.as_ref().is_some_and(|owner| owner.uid == uid))
        else {
            return false;
        };
        *slot = None;

        true
    }

    /// Returns whether the set holds the given owner identifier.
    #[must_use = "the caller needs the membership answer"]
    pub fn contains(&self, uid: Uid) -> bool {
        self.iter().any(|owner| owner.uid == uid)
    }

    /// Iterates over the stored owner references.
    pub fn iter(&self) -> impl Iterator<Item = Ref> + '_ {
        self.entries.iter().filter_map(|slot| *slot)
    }

    /// Returns whether the set is empty.
    #[must_use = "the caller needs the emptiness answer"]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the number of stored owner references.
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
        self.len() == other.len() && self.iter().all(|owner| other.contains(owner.uid))
    }
}

impl Eq for Set {}
