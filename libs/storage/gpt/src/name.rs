//! Fixed-capacity GPT partition name.

use core::fmt;
use core::fmt::Write as _;
use core::str::FromStr;

use super::error::GptError;

/// Number of UTF-16 code units in a GPT partition name.
pub const NAME_UNITS: usize = 36;

/// A GPT partition name stored as up to [`NAME_UNITS`] UTF-16 code units.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Name {
    units: [u16; NAME_UNITS],
}

impl Name {
    /// Builds a name from a UTF-8 string.
    ///
    /// # Errors
    ///
    /// Returns [`GptError::NameTooLong`] when the encoded length exceeds
    /// [`NAME_UNITS`] and [`GptError::NameContainsNul`] when the string holds a NUL.
    pub fn new(name: &str) -> Result<Self, GptError> {
        if name.contains('\0') {
            return Err(GptError::NameContainsNul);
        }
        let encoded = name.encode_utf16();
        let units = encoded.clone().count();
        if units > NAME_UNITS {
            return Err(GptError::NameTooLong { units });
        }
        let mut stored = [0_u16; NAME_UNITS];
        for (slot, unit) in stored.iter_mut().zip(encoded) {
            *slot = unit;
        }

        Ok(Self { units: stored })
    }

    /// Returns the stored units up to the first zero unit.
    #[must_use = "callers need the name units to encode the entry"]
    pub fn as_units(&self) -> &[u16] {
        let end = self
            .units
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(NAME_UNITS);

        self.units.get(..end).unwrap_or_default()
    }

    /// Iterates over the name characters, replacing invalid UTF-16 sequences.
    pub fn chars(&self) -> impl Iterator<Item = char> + '_ {
        char::decode_utf16(self.as_units().iter().copied())
            .map(|decoded| decoded.unwrap_or(char::REPLACEMENT_CHARACTER))
    }

    /// Decodes the on-disk 36-unit field, stopping at the first zero unit.
    pub(crate) fn from_units(units: &[u16]) -> Self {
        let end = units
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(units.len())
            .min(NAME_UNITS);
        let mut stored = [0_u16; NAME_UNITS];
        if let (Some(dst), Some(src)) = (stored.get_mut(..end), units.get(..end)) {
            dst.copy_from_slice(src);
        }

        Self { units: stored }
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for character in self.chars() {
            f.write_char(character)?;
        }

        Ok(())
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Name(\"{self}\")")
    }
}

impl FromStr for Name {
    type Err = GptError;

    fn from_str(source: &str) -> Result<Self, Self::Err> {
        Self::new(source)
    }
}

impl PartialEq<str> for Name {
    fn eq(&self, other: &str) -> bool {
        self.as_units().iter().copied().eq(other.encode_utf16())
    }
}

impl PartialEq<&str> for Name {
    fn eq(&self, other: &&str) -> bool {
        self == *other
    }
}

#[cfg(test)]
#[cfg(feature = "alloc")]
mod tests {
    extern crate alloc;

    use alloc::format;
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn new_then_as_units_round_trips_ascii() {
        // ARRANGE
        let source = "EFI";

        // ACT
        let name = Name::new(source).expect("valid name");

        // ASSERT
        assert_eq!(name.as_units(), &[0x45, 0x46, 0x49]);
        assert_eq!(format!("{name}"), "EFI");
    }

    #[test]
    fn new_accepts_the_full_thirty_six_units() {
        // ARRANGE
        let source = "A".repeat(NAME_UNITS);

        // ACT
        let name = Name::new(&source).expect("boundary name must fit");

        // ASSERT
        assert_eq!(name.as_units().len(), NAME_UNITS);
    }

    #[test]
    fn new_rejects_thirty_seven_units() {
        // ARRANGE
        let source = "A".repeat(NAME_UNITS + 1);

        // ACT
        let error = Name::new(&source).unwrap_err();

        // ASSERT
        assert!(matches!(error, GptError::NameTooLong { units: 37 }));
    }

    #[test]
    fn new_rejects_nul() {
        // ARRANGE
        let source = "EFI\0";

        // ACT
        let error = Name::new(source).unwrap_err();

        // ASSERT
        assert!(matches!(error, GptError::NameContainsNul));
    }

    #[test]
    fn new_encodes_non_ascii_as_utf16() {
        // ARRANGE
        let source = "é🦀";

        // ACT
        let name = Name::new(source).expect("valid name");

        // ASSERT
        assert_eq!(name.as_units(), &[0xE9, 0xD83E, 0xDD80]);
        assert_eq!(format!("{name}"), source);
    }

    #[test]
    fn from_units_stops_at_first_zero() {
        // ARRANGE
        let units = [0x41, 0x42, 0, 0x43];

        // ACT
        let name = Name::from_units(&units);

        // ASSERT
        assert_eq!(name.as_units(), &[0x41, 0x42]);
    }

    #[test]
    fn from_units_decodes_a_full_field() {
        // ARRANGE
        let units = [0x41_u16; NAME_UNITS];

        // ACT
        let name = Name::from_units(&units);

        // ASSERT
        assert_eq!(name.as_units().len(), NAME_UNITS);
        assert_eq!(name.chars().count(), NAME_UNITS);
    }

    #[test]
    fn chars_replaces_invalid_surrogates() {
        // ARRANGE
        let units = [0xD800];

        // ACT
        let name = Name::from_units(&units);

        // ASSERT
        assert_eq!(
            name.chars().collect::<Vec<_>>(),
            [char::REPLACEMENT_CHARACTER]
        );
    }

    #[test]
    fn debug_prints_the_quoted_name() {
        // ARRANGE
        let name = Name::new("EFI").expect("valid name");

        // ACT
        let debug = format!("{name:?}");

        // ASSERT
        assert_eq!(debug, "Name(\"EFI\")");
    }

    #[test]
    fn from_str_parses_a_valid_name() {
        // ARRANGE
        let source = "STATE";

        // ACT
        let name: Name = source.parse().expect("valid name");

        // ASSERT
        assert_eq!(name.as_units(), &[0x53, 0x54, 0x41, 0x54, 0x45]);
    }

    #[test]
    fn equality_against_str_matches_encoded_length() {
        // ARRANGE
        let name = Name::new("EFI").expect("valid name");

        // ACT
        let equal = name == "EFI";
        let longer = name == "EFI ";
        let shorter = name == "EF";

        // ASSERT
        assert!(equal);
        assert!(!longer);
        assert!(!shorter);
    }
}
