//! Allocation-free mathematical comparison over JSON numbers.

use core::cmp::Ordering;

use serde_json::Number;

const EXPONENT_MASK: u64 = 0x7ff;
const FRACTION_MASK: u64 = (1_u64 << 52) - 1;
const IMPLICIT_BIT: u64 = 1_u64 << 52;

#[derive(Clone, Copy)]
enum Kind {
    Signed(i64),
    Unsigned(u64),
    Float(f64),
}

/// Compares two JSON numbers mathematically.
#[must_use = "the ordering must be used"]
pub fn compare(left: &Number, right: &Number) -> Option<Ordering> {
    compare_kinds(kind(left), kind(right))
}

/// Returns whether two JSON numbers are mathematically equal.
#[must_use = "callers need the equality answer"]
pub fn equals(left: &Number, right: &Number) -> bool {
    compare(left, right) == Some(Ordering::Equal)
}

fn kind(number: &Number) -> Kind {
    if let Some(value) = number.as_i64() {
        Kind::Signed(value)
    } else if let Some(value) = number.as_u64() {
        Kind::Unsigned(value)
    } else {
        Kind::Float(number.as_f64().unwrap_or(f64::NAN))
    }
}

fn compare_kinds(left: Kind, right: Kind) -> Option<Ordering> {
    match (left, right) {
        (Kind::Signed(left), Kind::Signed(right)) => Some(left.cmp(&right)),
        (Kind::Unsigned(left), Kind::Unsigned(right)) => Some(left.cmp(&right)),
        (Kind::Float(left), Kind::Float(right)) => left.partial_cmp(&right),
        (Kind::Signed(left), Kind::Unsigned(right)) => Some(compare_i64_u64(left, right)),
        (Kind::Unsigned(left), Kind::Signed(right)) => Some(compare_i64_u64(right, left).reverse()),
        (Kind::Signed(left), Kind::Float(right)) => compare_i64_float(left, right),
        (Kind::Float(left), Kind::Signed(right)) => {
            compare_i64_float(right, left).map(Ordering::reverse)
        }
        (Kind::Unsigned(left), Kind::Float(right)) => compare_u64_float(left, right),
        (Kind::Float(left), Kind::Unsigned(right)) => {
            compare_u64_float(right, left).map(Ordering::reverse)
        }
    }
}

fn compare_i64_u64(signed: i64, unsigned: u64) -> Ordering {
    if signed < 0 {
        return Ordering::Less;
    }

    signed.unsigned_abs().cmp(&unsigned)
}

fn compare_i64_float(integer: i64, float: f64) -> Option<Ordering> {
    if float.is_nan() {
        return None;
    }
    let bits = float.to_bits();
    let exponent = exponent(bits);
    if is_float_zero(bits, exponent) {
        return Some(integer.cmp(&0));
    }
    let negative = bits >> 63_u32 != 0;
    if negative {
        if integer >= 0 {
            return Some(Ordering::Greater);
        }

        return Some(compare_magnitude(integer.unsigned_abs(), bits, exponent).reverse());
    }
    if integer < 0 {
        return Some(Ordering::Less);
    }

    Some(compare_magnitude(integer.unsigned_abs(), bits, exponent))
}

fn compare_u64_float(integer: u64, float: f64) -> Option<Ordering> {
    if float.is_nan() {
        return None;
    }
    let bits = float.to_bits();
    let exponent = exponent(bits);
    if is_float_zero(bits, exponent) {
        return Some(compare_zero(integer));
    }
    if bits >> 63_u32 != 0 {
        return Some(Ordering::Greater);
    }

    Some(compare_magnitude(integer, bits, exponent))
}

fn compare_magnitude(integer: u64, bits: u64, exponent: u32) -> Ordering {
    let fraction = bits & FRACTION_MASK;
    if exponent == 0 {
        return if integer == 0 {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }
    if exponent >= 1023 + 64 {
        return Ordering::Less;
    }
    if exponent < 1023 {
        return if integer == 0 {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }
    let exponent = exponent.saturating_sub(1023);
    let significand = IMPLICIT_BIT | fraction;
    if exponent < 52 {
        let shift = 52_u32.saturating_sub(exponent);
        let whole = significand >> shift;
        if integer != whole {
            return integer.cmp(&whole);
        }
        let remainder_mask = (1_u64 << shift).wrapping_sub(1);

        return if significand & remainder_mask == 0 {
            Ordering::Equal
        } else {
            Ordering::Less
        };
    }
    let integer_value = significand << exponent.saturating_sub(52);

    if integer == integer_value {
        Ordering::Equal
    } else {
        integer.cmp(&integer_value)
    }
}

const fn is_float_zero(bits: u64, exponent: u32) -> bool {
    exponent == 0 && bits & FRACTION_MASK == 0
}

const fn compare_zero(integer: u64) -> Ordering {
    if integer == 0 {
        Ordering::Equal
    } else {
        Ordering::Greater
    }
}

fn exponent(bits: u64) -> u32 {
    let raw = (bits >> 52_u32) & EXPONENT_MASK;

    u32::try_from(raw).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use serde_json::Number;

    use super::*;

    fn signed(value: i64) -> Number {
        Number::from(value)
    }

    fn unsigned(value: u64) -> Number {
        Number::from(value)
    }

    fn float(value: f64) -> Number {
        Number::from_f64(value).unwrap()
    }

    #[test]
    fn compares_signed_unsigned_and_float_forms_exactly() {
        // ARRANGE
        let two_53 = f64::from_bits((1023_u64 + 53) << 52);
        let two_63 = f64::from_bits((1023_u64 + 63) << 52);
        let two_64 = f64::from_bits((1023_u64 + 64) << 52);
        let cases = [
            (signed(1), unsigned(1), Some(Ordering::Equal)),
            (unsigned(1), float(1.0), Some(Ordering::Equal)),
            (signed(0), float(-0.0), Some(Ordering::Equal)),
            (float(0.0), float(-0.0), Some(Ordering::Equal)),
            (signed(-3), float(-3.0), Some(Ordering::Equal)),
            (signed(-3), float(-2.5), Some(Ordering::Less)),
            (signed(-3), float(-3.5), Some(Ordering::Greater)),
            (signed(2), float(1.5), Some(Ordering::Greater)),
            (signed(i64::MAX), float(two_63), Some(Ordering::Less)),
            (signed(i64::MIN), unsigned(u64::MAX), Some(Ordering::Less)),
            (
                unsigned(u64::MAX),
                signed(i64::MAX),
                Some(Ordering::Greater),
            ),
            (unsigned(u64::MAX), float(two_64), Some(Ordering::Less)),
            (
                signed((1_i64 << 53) + 1),
                float(two_53),
                Some(Ordering::Greater),
            ),
            (unsigned(0), float(-0.5), Some(Ordering::Greater)),
            (signed(0), float(-0.5), Some(Ordering::Greater)),
            (signed(1), float(5e-324), Some(Ordering::Greater)),
            (signed(0), float(5e-324), Some(Ordering::Less)),
            (unsigned(2), float(2.0), Some(Ordering::Equal)),
            (unsigned(2), float(1.5), Some(Ordering::Greater)),
            (signed(-1), float(-0.5), Some(Ordering::Less)),
            (unsigned(1), float(-0.5), Some(Ordering::Greater)),
        ];

        // ACT
        let orderings: Vec<Option<Ordering>> = cases
            .iter()
            .map(|entry| compare(&entry.0, &entry.1))
            .collect();

        // ASSERT
        for (index, entry) in cases.iter().enumerate() {
            assert_eq!(orderings[index], entry.2, "case {index}");
        }
        assert!(equals(&signed(1), &float(1.0)));
        assert!(equals(&signed(-3), &float(-3.0)));
        assert!(equals(&unsigned(0), &float(-0.0)));
        assert!(equals(&unsigned(u64::MAX), &unsigned(u64::MAX)));
        assert!(!equals(&signed(1), &float(1.5)));
        assert!(!equals(&signed((1_i64 << 53) + 1), &float(two_53)));
        assert!(!equals(&signed(1), &unsigned(2)));
    }

    #[test]
    fn non_finite_numbers_cannot_be_constructed() {
        // ARRANGE
        let non_finite = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];

        // ACT
        let accepted: Vec<bool> = non_finite
            .iter()
            .map(|value| Number::from_f64(*value).is_some())
            .collect();

        // ASSERT
        assert_eq!(accepted, vec![false, false, false]);
        assert!(Number::from_f64(1.5).is_some());
    }
}
