//! Fixed-capacity set of owner references.

use crate::bounded;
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

impl bounded::Entry for Ref {
    type Key = Uid;

    fn key(&self) -> Uid {
        self.uid
    }
}

/// Bounded set of owner references keyed by [`Uid`].
pub type Set = bounded::Set<Ref, 4>;

impl Set {
    /// Returns whether the set holds the given owner identifier.
    #[must_use = "the caller needs the membership answer"]
    pub fn contains(&self, uid: Uid) -> bool {
        self.has(uid)
    }
}
