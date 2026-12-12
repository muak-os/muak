//! Dynamic text types used by conditions and validation.

use alloc::borrow::Cow;
use alloc::string::String;
use core::fmt;

/// Text that is either borrowed from a static string or owned at runtime.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Text(Cow<'static, str>);

impl Text {
    /// Wraps a static string without allocating.
    #[must_use = "the text must be stored or used"]
    pub const fn new(value: &'static str) -> Self {
        Self(Cow::Borrowed(value))
    }

    /// Wraps a runtime string as owned text.
    #[must_use = "the text must be stored or used"]
    pub fn owned<S: Into<String>>(value: S) -> Self {
        Self(Cow::Owned(value.into()))
    }

    /// Returns the text as a string slice.
    #[must_use = "callers need the string value"]
    pub fn as_str(&self) -> &str {
        self.0.as_ref()
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Reason code attached to a condition or validation failure.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reason(Text);

impl Reason {
    /// Wraps a static reason string.
    #[must_use = "the reason must be stored or used"]
    pub const fn new(value: &'static str) -> Self {
        Self(Text::new(value))
    }

    /// Wraps a runtime reason string.
    #[must_use = "the reason must be stored or used"]
    pub fn owned<S: Into<String>>(value: S) -> Self {
        Self(Text::owned(value))
    }

    /// Returns the reason string.
    #[must_use = "callers need the string value"]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Human readable message attached to a condition.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Message(Text);

impl Message {
    /// Wraps a static message string.
    #[must_use = "the message must be stored or used"]
    pub const fn new(value: &'static str) -> Self {
        Self(Text::new(value))
    }

    /// Wraps a runtime message string.
    #[must_use = "the message must be stored or used"]
    pub fn owned<S: Into<String>>(value: S) -> Self {
        Self(Text::owned(value))
    }

    /// Returns the message string.
    #[must_use = "callers need the string value"]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Path of the field a validation error points at.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldPath(Text);

impl FieldPath {
    /// Wraps a static field path string.
    #[must_use = "the path must be stored or used"]
    pub const fn new(value: &'static str) -> Self {
        Self(Text::new(value))
    }

    /// Wraps a runtime field path string.
    #[must_use = "the path must be stored or used"]
    pub fn owned<S: Into<String>>(value: S) -> Self {
        Self(Text::owned(value))
    }

    /// Returns the path string.
    #[must_use = "callers need the string value"]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for FieldPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
