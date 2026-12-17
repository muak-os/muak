//! Allocation-free numeric ordering across integer and float variants.

use core::cmp::Ordering;

use super::Number;

const EXPONENT_MASK: u64 = 0x7ff;
const FRACTION_MASK: u64 = (1_u64 << 52) - 1;
const IMPLICIT_BIT: u64 = 1_u64 << 52;

/// Compares two numbers without allocating, returning `None` for unordered floats.
pub(crate) fn compare_numbers(left: Number, right: Number) -> Option<Ordering> {
    match (left, right) {
        (Number::Signed(left), Number::Signed(right)) => Some(left.cmp(&right)),
        (Number::Unsigned(left), Number::Unsigned(right)) => Some(left.cmp(&right)),
        (Number::Float(left), Number::Float(right)) => left.partial_cmp(&right),
        (Number::Signed(left), Number::Unsigned(right)) => Some(compare_i64_u64(left, right)),
        (Number::Unsigned(left), Number::Signed(right)) => {
            Some(compare_i64_u64(right, left).reverse())
        }
        (Number::Signed(left), Number::Float(right)) => compare_i64_float(left, right),
        (Number::Float(left), Number::Signed(right)) => {
            compare_i64_float(right, left).map(Ordering::reverse)
        }
        (Number::Unsigned(left), Number::Float(right)) => compare_u64_float(left, right),
        (Number::Float(left), Number::Unsigned(right)) => {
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
    let bits = float.to_bits();
    if float.is_nan() {
        return None;
    }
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
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;
    use crate::value::Value;

    #[test]
    fn compares_mixed_numbers_exactly_without_allocating() {
        // ARRANGE
        let two_53 = f64::from_bits((1023_u64 + 53) << 52);
        let two_63 = f64::from_bits((1023_u64 + 63) << 52);
        let two_64 = f64::from_bits((1023_u64 + 64) << 52);
        let cases = [
            (Number::Signed(i64::MAX), Number::Float(two_63)),
            (Number::Signed(-1), Number::Float(-0.5)),
            (Number::Signed(0), Number::Float(-0.5)),
            (Number::Unsigned(0), Number::Float(-0.5)),
            (Number::Unsigned(u64::MAX), Number::Float(two_64)),
            (Number::Unsigned(2), Number::Float(1.5)),
            (Number::Signed(-3), Number::Float(-2.5)),
            (Number::Signed(-3), Number::Float(-3.5)),
            (Number::Signed(2), Number::Float(2.0)),
            (Number::Unsigned(0), Number::Float(0.0)),
            (Number::Signed(1), Number::Float(5e-324)),
            (Number::Signed(-1), Number::Float(f64::NEG_INFINITY)),
            (Number::Signed(0), Number::Float(-0.0)),
            (Number::Unsigned(0), Number::Float(-0.0)),
            (Number::Unsigned(u64::MAX), Number::Signed(i64::MIN)),
            (Number::Unsigned(u64::MAX), Number::Signed(i64::MAX)),
            (Number::Signed((1_i64 << 53) + 1), Number::Float(two_53)),
            (Number::Unsigned(u64::MAX), Number::Float(f64::INFINITY)),
            (Number::Unsigned(u64::MAX), Number::Float(f64::NEG_INFINITY)),
            (Number::Float(f64::INFINITY), Number::Unsigned(u64::MAX)),
            (Number::Float(f64::NEG_INFINITY), Number::Unsigned(u64::MAX)),
        ];

        // ACT
        let orderings: Vec<Option<Ordering>> = cases
            .iter()
            .map(|entry| compare_numbers(entry.0, entry.1))
            .collect();

        // ASSERT
        assert_eq!(
            orderings,
            vec![
                Some(Ordering::Less),
                Some(Ordering::Less),
                Some(Ordering::Greater),
                Some(Ordering::Greater),
                Some(Ordering::Less),
                Some(Ordering::Greater),
                Some(Ordering::Less),
                Some(Ordering::Greater),
                Some(Ordering::Equal),
                Some(Ordering::Equal),
                Some(Ordering::Greater),
                Some(Ordering::Greater),
                Some(Ordering::Equal),
                Some(Ordering::Equal),
                Some(Ordering::Greater),
                Some(Ordering::Greater),
                Some(Ordering::Greater),
                Some(Ordering::Less),
                Some(Ordering::Greater),
                Some(Ordering::Greater),
                Some(Ordering::Less),
            ]
        );
        assert_eq!(
            compare_numbers(Number::Signed(2), Number::Float(f64::NAN)),
            None
        );
        assert_eq!(
            compare_numbers(Number::Unsigned(2), Number::Float(f64::NAN)),
            None
        );
        assert_eq!(
            compare_numbers(Number::Signed(3), Number::Float(-0.5)),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_numbers(Number::Unsigned(3), Number::Float(1.5)),
            Some(Ordering::Greater)
        );
    }

    #[test]
    fn equality_matches_ordering_across_variants() {
        // ARRANGE
        let cases = [
            (Number::Signed(1), Number::Unsigned(1)),
            (Number::Unsigned(1), Number::Float(1.0)),
            (Number::Float(0.0), Number::Signed(0)),
            (Number::Signed(0), Number::Float(-0.0)),
            (Number::Float(0.0), Number::Float(-0.0)),
            (Number::Signed(-3), Number::Float(-3.0)),
            (Number::Unsigned(u64::MAX), Number::Float(f64::INFINITY)),
            (Number::Unsigned(u64::MAX), Number::Float(f64::NEG_INFINITY)),
            (
                Number::Signed((1_i64 << 53) + 1),
                Number::Float(9_007_199_254_740_992.0),
            ),
            (Number::Float(f64::NAN), Number::Float(f64::NAN)),
            (Number::Signed(3), Number::Float(-0.5)),
        ];

        // ACT
        let outcomes: Vec<(bool, bool)> = cases
            .iter()
            .map(|&(left, right)| {
                (
                    Value::Number(left) == Value::Number(right),
                    compare_numbers(left, right) == Some(Ordering::Equal),
                )
            })
            .collect();

        // ASSERT
        for (index, &(equal, ordered_equal)) in outcomes.iter().enumerate() {
            assert_eq!(equal, ordered_equal, "case {index}");
        }
        assert!(outcomes[0].0);
        assert!(!outcomes[9].0);
    }
}
