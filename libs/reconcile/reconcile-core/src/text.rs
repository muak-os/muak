//! Owned or static text used for validation field paths and reasons.

use alloc::borrow::Cow;
use alloc::string::String;
use core::fmt;

macro_rules! text_newtype {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Cow<'static, str>);

        impl $name {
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
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

text_newtype!(FieldPath, "Relative path of a validation failure.");

text_newtype!(Reason, "Short deterministic validation reason.");

#[cfg(test)]
mod tests {
    use alloc::format;

    use super::*;

    #[test]
    fn static_and_owned_text_render() {
        // ARRANGE
        let static_path = FieldPath::new("spec");
        let owned_path = FieldPath::owned(String::from("nested.value"));
        let reason = Reason::new("missing field");

        // ACT
        let rendered = format!("{static_path} {owned_path} {reason}");

        // ASSERT
        assert_eq!(rendered, "spec nested.value missing field");
        assert_eq!(owned_path.as_str(), "nested.value");
        assert_eq!(reason, Reason::owned(String::from("missing field")));
    }
}
