//! Validated resource names.

use alloc::string::String;
use core::fmt;
use core::str::FromStr;

use crate::failure::NameError;

/// Maximum length in bytes of a resource name.
pub const MAX_NAME_LEN: usize = 63;

/// Validated resource name: non-empty UTF-8 of at most [`MAX_NAME_LEN`] bytes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(String);

impl Name {
    /// Validates and copies a resource name.
    ///
    /// # Errors
    ///
    /// Returns [`NameError`] when the name is empty or longer than [`MAX_NAME_LEN`] bytes.
    pub fn new(value: &str) -> Result<Self, NameError> {
        validate(value)?;

        Ok(Self(String::from(value)))
    }

    /// Validates a resource name without copying it.
    ///
    /// # Errors
    ///
    /// Returns [`NameError`] when the name is empty or longer than [`MAX_NAME_LEN`] bytes.
    pub const fn validate(value: &str) -> Result<(), NameError> {
        validate(value)
    }

    /// Returns the name as a string slice.
    #[must_use = "callers need the string value"]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consumes the name and returns its owned string.
    #[must_use = "callers need the owned string"]
    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl AsRef<str> for Name {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for Name {
    type Err = NameError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl TryFrom<String> for Name {
    type Error = NameError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        validate(&value)?;

        Ok(Self(value))
    }
}

const fn validate(value: &str) -> Result<(), NameError> {
    if value.is_empty() {
        return Err(NameError::Empty);
    }
    if value.len() > MAX_NAME_LEN {
        return Err(NameError::TooLong);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_bounded_non_empty_names() {
        // ARRANGE
        let exact = "a".repeat(MAX_NAME_LEN);
        let unicode = "é".repeat(20);

        // ACT
        let exact_name = Name::new(&exact);
        let unicode_name = Name::new(&unicode);
        let owned = Name::try_from(String::from("link0"));

        // ASSERT
        exact_name.unwrap();
        assert_eq!(unicode_name.unwrap().as_str(), unicode);
        assert_eq!(owned.unwrap().as_str(), "link0");
        assert_eq!(Name::validate("ok"), Ok(()));
    }

    #[test]
    fn rejects_empty_and_overlong_names() {
        // ARRANGE
        let too_long = "a".repeat(MAX_NAME_LEN + 1);
        let multibyte = "é".repeat(32);

        // ACT
        let empty = Name::new("");
        let long = Name::new(&too_long);
        let bytes = Name::new(&multibyte);

        // ASSERT
        assert_eq!(empty, Err(NameError::Empty));
        assert_eq!(long, Err(NameError::TooLong));
        assert_eq!(bytes, Err(NameError::TooLong));
        assert_eq!("x".parse::<Name>().unwrap().as_str(), "x");
    }
}
