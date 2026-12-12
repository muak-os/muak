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

text_newtype!(
    /// Reason code attached to a condition or validation failure.
    Reason
);

text_newtype!(
    /// Human readable message attached to a condition.
    Message
);

text_newtype!(
    /// Path of the field a validation error points at.
    FieldPath
);
