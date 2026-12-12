//! Failure returned when inserting into a fixed-capacity set.

use core::fmt;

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
