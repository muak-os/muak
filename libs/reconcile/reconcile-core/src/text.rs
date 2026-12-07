//! Static text types used by conditions and validation.

use core::fmt;

/// Reason code attached to a condition or validation failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reason(&'static str);

impl Reason {
    /// Wraps a static reason string.
    #[must_use = "the reason must be stored or used"]
    pub const fn new(value: &'static str) -> Self {
        Self(value)
    }

    /// Returns the reason string.
    #[must_use = "callers need the string value"]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// Human readable message attached to a condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Message(&'static str);

impl Message {
    /// Wraps a static message string.
    #[must_use = "the message must be stored or used"]
    pub const fn new(value: &'static str) -> Self {
        Self(value)
    }

    /// Returns the message string.
    #[must_use = "callers need the string value"]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// Path of the field a validation error points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldPath(&'static str);

impl FieldPath {
    /// Wraps a static field path string.
    #[must_use = "the path must be stored or used"]
    pub const fn new(value: &'static str) -> Self {
        Self(value)
    }

    /// Returns the path string.
    #[must_use = "callers need the string value"]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for FieldPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
