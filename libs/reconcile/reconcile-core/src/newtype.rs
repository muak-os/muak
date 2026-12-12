//! Newtype macros shared by the key, condition and text types, expanded where `fmt` is in scope.

/// Defines a newtype over a static string with a constructor, an accessor and a display impl.
macro_rules! str_newtype {
    ($(#[$attr:meta])* $name:ident) => {
        $(#[$attr])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(&'static str);

        impl $name {
            /// Wraps a static string.
            #[must_use = "the value must be stored or used"]
            pub const fn new(value: &'static str) -> Self {
                Self(value)
            }

            /// Returns the string value.
            #[must_use = "callers need the string value"]
            pub const fn as_str(self) -> &'static str {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.0)
            }
        }
    };
}

/// Defines a newtype over `Text` with static and owned constructors, an accessor and a display impl, expanded where `Text` and `String` are in scope.
macro_rules! text_newtype {
    ($(#[$attr:meta])* $name:ident) => {
        $(#[$attr])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Text);

        impl $name {
            /// Wraps a static string without allocating.
            #[must_use = "the value must be stored or used"]
            pub const fn new(value: &'static str) -> Self {
                Self(Text::new(value))
            }

            /// Wraps a runtime string as owned text.
            #[must_use = "the value must be stored or used"]
            pub fn owned<S: Into<String>>(value: S) -> Self {
                Self(Text::owned(value))
            }

            /// Returns the text as a string slice.
            #[must_use = "callers need the string value"]
            pub fn as_str(&self) -> &str {
                self.0.as_str()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}
