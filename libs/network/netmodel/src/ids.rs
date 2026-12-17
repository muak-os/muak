//! Opaque backend link identifiers.

/// Opaque backend link identifier.
///
/// The value is only meaningful for comparison within one backend or inventory snapshot. It is
/// explicitly not a Linux ifindex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LinkId(u32);

impl LinkId {
    /// Creates a link identifier from its backend value.
    #[must_use = "the identifier must be stored or compared"]
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    /// Returns the backend value of the identifier.
    #[must_use = "callers need the value to pass it back to the backend"]
    pub const fn get(self) -> u32 {
        self.0
    }
}
