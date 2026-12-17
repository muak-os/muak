//! Inherent numeric helpers for the canonical number type.

use core::cmp::Ordering;

use super::{Number, compare_numbers};

impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        compare_numbers(*self, *other) == Some(Ordering::Equal)
    }
}

impl Number {
    /// Builds a signed number.
    #[must_use = "the number must be stored or used"]
    pub const fn signed(value: i64) -> Self {
        Self::Signed(value)
    }

    /// Builds an unsigned number.
    #[must_use = "the number must be stored or used"]
    pub const fn unsigned(value: u64) -> Self {
        Self::Unsigned(value)
    }

    /// Builds a floating point number.
    #[must_use = "the number must be stored or used"]
    pub const fn float(value: f64) -> Self {
        Self::Float(value)
    }

    /// Returns whether the number is finite.
    #[must_use = "callers need the finiteness answer"]
    pub const fn is_finite(self) -> bool {
        match self {
            Self::Float(value) => value.is_finite(),
            Self::Signed(_) | Self::Unsigned(_) => true,
        }
    }

    /// Returns the number as a signed integer when representable.
    #[must_use = "the caller needs the numeric value"]
    pub fn as_i64(self) -> Option<i64> {
        match self {
            Self::Signed(value) => Some(value),
            Self::Unsigned(value) => i64::try_from(value).ok(),
            Self::Float(_) => None,
        }
    }

    /// Returns the number as an unsigned integer when representable.
    #[must_use = "the caller needs the numeric value"]
    pub fn as_u64(self) -> Option<u64> {
        match self {
            Self::Signed(value) => u64::try_from(value).ok(),
            Self::Unsigned(value) => Some(value),
            Self::Float(_) => None,
        }
    }

    /// Returns the floating point value when stored as a float.
    #[must_use = "the caller needs the numeric value"]
    pub const fn as_float(self) -> Option<f64> {
        match self {
            Self::Float(value) => Some(value),
            Self::Signed(_) | Self::Unsigned(_) => None,
        }
    }
}
