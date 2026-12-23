//! Checked byte-slice read primitives.

use crate::error::{ByteAccessError, Result};

macro_rules! numbers {
    ($($name:ident: $ty:ty, $from:ident, $order:literal;)*) => {
        $(
            #[doc = concat!(
                "Reads a `", stringify!($ty), "` from `data` at `offset` in ", $order,
                " byte order."
            )]
            ///
            /// # Errors
            ///
            /// Returns [`ByteAccessError::Overflow`] when `offset` plus the type size overflows,
            /// and [`ByteAccessError::Truncated`] when `data` is too short.
            #[inline]
            pub fn $name(data: &[u8], offset: usize) -> Result<$ty> {
                array::<{ core::mem::size_of::<$ty>() }>(data, offset).map(<$ty>::$from)
            }
        )*
    };
}

/// Reads a single byte from `data` at `offset`.
///
/// # Errors
///
/// Returns [`ByteAccessError::Overflow`] when `offset` plus one overflows, and
/// [`ByteAccessError::Truncated`] when `offset` is out of bounds.
#[inline]
pub fn byte(data: &[u8], offset: usize) -> Result<u8> {
    array::<1>(data, offset).map(u8::from_le_bytes)
}

numbers! {
    u16_le: u16, from_le_bytes, "little-endian";
    u16_be: u16, from_be_bytes, "big-endian";
    u32_le: u32, from_le_bytes, "little-endian";
    u32_be: u32, from_be_bytes, "big-endian";
    u64_le: u64, from_le_bytes, "little-endian";
    u64_be: u64, from_be_bytes, "big-endian";
    u128_le: u128, from_le_bytes, "little-endian";
    u128_be: u128, from_be_bytes, "big-endian";
    i16_le: i16, from_le_bytes, "little-endian";
    i16_be: i16, from_be_bytes, "big-endian";
    i32_le: i32, from_le_bytes, "little-endian";
    i32_be: i32, from_be_bytes, "big-endian";
    i64_le: i64, from_le_bytes, "little-endian";
    i64_be: i64, from_be_bytes, "big-endian";
    i128_le: i128, from_le_bytes, "little-endian";
    i128_be: i128, from_be_bytes, "big-endian";
    f32_le: f32, from_le_bytes, "little-endian";
    f32_be: f32, from_be_bytes, "big-endian";
    f64_le: f64, from_le_bytes, "little-endian";
    f64_be: f64, from_be_bytes, "big-endian";
}

/// Borrows `len` bytes from `data` starting at `offset`.
///
/// # Errors
///
/// Returns [`ByteAccessError::Overflow`] when `offset + len` overflows, and
/// [`ByteAccessError::Truncated`] when `data` is too short.
#[inline]
pub fn bytes(data: &[u8], offset: usize, len: usize) -> Result<&[u8]> {
    let end = checked_end(data.len(), offset, len)?;

    data.get(offset..end).ok_or(ByteAccessError::Truncated {
        available: data.len(),
        required: end,
    })
}

/// Copies a fixed-size byte array from `data` starting at `offset`.
///
/// # Errors
///
/// Returns [`ByteAccessError::Overflow`] when `offset + N` overflows, and
/// [`ByteAccessError::Truncated`] when `data` is too short.
#[inline]
pub fn array<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N]> {
    let end = checked_end(data.len(), offset, N)?;
    let slice = data.get(offset..end).ok_or(ByteAccessError::Truncated {
        available: data.len(),
        required: end,
    })?;
    let bytes = slice.first_chunk::<N>().ok_or(ByteAccessError::Truncated {
        available: data.len(),
        required: end,
    })?;

    Ok(*bytes)
}

#[inline]
fn checked_end(available: usize, offset: usize, size: usize) -> Result<usize> {
    let end = offset.checked_add(size).ok_or(ByteAccessError::Overflow)?;
    if end > available {
        return Err(ByteAccessError::Truncated {
            available,
            required: end,
        });
    }

    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ByteAccessError;

    #[test]
    fn byte_reads_at_an_unaligned_offset() {
        // ARRANGE
        let data = [0x10, 0x20, 0xAB, 0x40];

        // ACT
        let value = byte(&data, 2).unwrap();

        // ASSERT
        assert_eq!(value, 0xAB);
    }

    #[test]
    fn unsigned_integers_decode_both_endiannesses() {
        // ARRANGE
        let offset = 0_usize;

        // ACT
        let values = (
            u16_le(&[0x34, 0x12], offset),
            u16_be(&[0x12, 0x34], offset),
            u32_le(&[0x78, 0x56, 0x34, 0x12], offset),
            u32_be(&[0x12, 0x34, 0x56, 0x78], offset),
            u64_le(&[0xEF, 0xCD, 0xAB, 0x89, 0x67, 0x45, 0x23, 0x01], offset),
            u64_be(&[0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF], offset),
            u128_le(
                &[
                    0x10, 0x32, 0x54, 0x76, 0x98, 0xBA, 0xDC, 0xFE, 0xEF, 0xCD, 0xAB, 0x89, 0x67,
                    0x45, 0x23, 0x01,
                ],
                offset,
            ),
            u128_be(
                &[
                    0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0xFE, 0xDC, 0xBA, 0x98, 0x76,
                    0x54, 0x32, 0x10,
                ],
                offset,
            ),
        );

        // ASSERT
        assert_eq!(
            values,
            (
                Ok(0x1234_u16),
                Ok(0x1234_u16),
                Ok(0x1234_5678_u32),
                Ok(0x1234_5678_u32),
                Ok(0x0123_4567_89AB_CDEF_u64),
                Ok(0x0123_4567_89AB_CDEF_u64),
                Ok(0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210_u128),
                Ok(0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210_u128),
            )
        );
    }

    #[test]
    fn signed_integers_decode_both_endiannesses() {
        // ARRANGE
        let offset = 0_usize;

        // ACT
        let values = (
            i16_le(&[0xFE, 0xFF], offset),
            i16_be(&[0xFF, 0xFE], offset),
            i32_le(&[0xFE, 0xFF, 0xFF, 0xFF], offset),
            i32_be(&[0xFF, 0xFF, 0xFF, 0xFE], offset),
            i64_le(&[0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF], offset),
            i64_be(&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFE], offset),
            i128_le(
                &[
                    0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
                    0xFF, 0xFF, 0xFF,
                ],
                offset,
            ),
            i128_be(
                &[
                    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
                    0xFF, 0xFF, 0xFE,
                ],
                offset,
            ),
        );

        // ASSERT
        assert_eq!(
            values,
            (
                Ok(-2_i16),
                Ok(-2_i16),
                Ok(-2_i32),
                Ok(-2_i32),
                Ok(-2_i64),
                Ok(-2_i64),
                Ok(-2_i128),
                Ok(-2_i128),
            )
        );
    }

    #[test]
    fn floats_decode_both_endiannesses() {
        // ARRANGE
        let offset = 0_usize;

        // ACT
        let values = (
            f32_le(&[0x00, 0x00, 0xC0, 0x3F], offset).map(f32::to_bits),
            f32_be(&[0x3F, 0xC0, 0x00, 0x00], offset).map(f32::to_bits),
            f64_le(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xF8, 0x3F], offset).map(f64::to_bits),
            f64_be(&[0x3F, 0xF8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00], offset).map(f64::to_bits),
        );

        // ASSERT
        assert_eq!(
            values,
            (
                Ok(1.5_f32.to_bits()),
                Ok(1.5_f32.to_bits()),
                Ok(1.5_f64.to_bits()),
                Ok(1.5_f64.to_bits()),
            )
        );
    }

    #[test]
    fn bytes_returns_a_zero_copy_slice() {
        // ARRANGE
        let data = [0xAA, 0x10, 0x20, 0x30, 0xBB];

        // ACT
        let slice = bytes(&data, 1, 3).unwrap();

        // ASSERT
        assert_eq!(slice, &[0x10, 0x20, 0x30]);
        assert_eq!(slice.as_ptr(), data[1..].as_ptr());
    }

    #[test]
    fn zero_length_bytes_and_array_succeed_at_and_beyond_the_end() {
        // ARRANGE
        let data = [0x01, 0x02];

        // ACT
        let results = (
            bytes(&data, 2, 0),
            array::<0>(&data, 2),
            bytes(&data, 3, 0),
            array::<0>(&data, 3),
        );

        // ASSERT
        assert_eq!(
            results,
            (
                Ok(&[][..]),
                Ok([]),
                Err(ByteAccessError::Truncated {
                    available: 2,
                    required: 3,
                }),
                Err(ByteAccessError::Truncated {
                    available: 2,
                    required: 3,
                }),
            )
        );
    }

    #[test]
    fn array_copies_a_fixed_size_window() {
        // ARRANGE
        let data = [0x01, 0x02, 0x03, 0x04];

        // ACT
        let array = array::<3>(&data, 1).unwrap();

        // ASSERT
        assert_eq!(array, [0x02, 0x03, 0x04]);
    }

    #[test]
    fn truncated_reads_report_exact_payloads() {
        // ARRANGE
        let data = [0x01, 0x02, 0x03];

        // ACT
        let results = (
            byte(&data, 3),
            u32_be(&data, 1),
            array::<4>(&data, 0),
            bytes(&data, 2, 2),
        );

        // ASSERT
        assert_eq!(
            results,
            (
                Err(ByteAccessError::Truncated {
                    available: 3,
                    required: 4,
                }),
                Err(ByteAccessError::Truncated {
                    available: 3,
                    required: 5,
                }),
                Err(ByteAccessError::Truncated {
                    available: 3,
                    required: 4,
                }),
                Err(ByteAccessError::Truncated {
                    available: 3,
                    required: 4,
                }),
            )
        );
    }

    #[test]
    fn offset_overflow_returns_overflow() {
        // ARRANGE
        let data = [0x01, 0x02, 0x03, 0x04];

        // ACT
        let results = (
            byte(&data, usize::MAX),
            u32_le(&data, usize::MAX),
            array::<2>(&data, usize::MAX),
            bytes(&data, usize::MAX, 1),
        );

        // ASSERT
        assert_eq!(
            results,
            (
                Err(ByteAccessError::Overflow),
                Err(ByteAccessError::Overflow),
                Err(ByteAccessError::Overflow),
                Err(ByteAccessError::Overflow),
            )
        );
    }
}
