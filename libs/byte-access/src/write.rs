//! Checked byte-slice write primitives.

use crate::error::{ByteAccessError, Result};

macro_rules! numbers {
    ($($name:ident: $ty:ty, $to:ident, $order:literal;)*) => {
        $(
            #[doc = concat!(
                "Writes a `", stringify!($ty), "` into `data` at `offset` in ", $order,
                " byte order."
            )]
            ///
            /// # Errors
            ///
            /// Returns [`ByteAccessError::Overflow`] when `offset` plus the type size
            /// overflows, and [`ByteAccessError::TooSmall`] when `data` is too short.
            #[inline]
            pub fn $name(data: &mut [u8], offset: usize, value: $ty) -> Result<()> {
                let capacity = data.len();
                let end = checked_end(capacity, offset, core::mem::size_of::<$ty>())?;
                let slot = data.get_mut(offset..end).ok_or(ByteAccessError::TooSmall {
                    capacity,
                    required: end,
                })?;
                slot.copy_from_slice(&value.$to());

                Ok(())
            }
        )*
    };
}

/// Writes a single byte into `data` at `offset`.
///
/// # Errors
///
/// Returns [`ByteAccessError::Overflow`] when `offset` plus one overflows, and
/// [`ByteAccessError::TooSmall`] when `data` is too short.
#[inline]
pub fn byte(data: &mut [u8], offset: usize, value: u8) -> Result<()> {
    bytes(data, offset, &[value])
}

numbers! {
    u16_le: u16, to_le_bytes, "little-endian";
    u16_be: u16, to_be_bytes, "big-endian";
    u32_le: u32, to_le_bytes, "little-endian";
    u32_be: u32, to_be_bytes, "big-endian";
    u64_le: u64, to_le_bytes, "little-endian";
    u64_be: u64, to_be_bytes, "big-endian";
    u128_le: u128, to_le_bytes, "little-endian";
    u128_be: u128, to_be_bytes, "big-endian";
    i16_le: i16, to_le_bytes, "little-endian";
    i16_be: i16, to_be_bytes, "big-endian";
    i32_le: i32, to_le_bytes, "little-endian";
    i32_be: i32, to_be_bytes, "big-endian";
    i64_le: i64, to_le_bytes, "little-endian";
    i64_be: i64, to_be_bytes, "big-endian";
    i128_le: i128, to_le_bytes, "little-endian";
    i128_be: i128, to_be_bytes, "big-endian";
    f32_le: f32, to_le_bytes, "little-endian";
    f32_be: f32, to_be_bytes, "big-endian";
    f64_le: f64, to_le_bytes, "little-endian";
    f64_be: f64, to_be_bytes, "big-endian";
}

/// Copies `source` into `data` starting at `offset`.
///
/// # Errors
///
/// Returns [`ByteAccessError::Overflow`] when `offset + source.len()` overflows, and
/// [`ByteAccessError::TooSmall`] when `data` is too short.
#[inline]
pub fn bytes(data: &mut [u8], offset: usize, source: &[u8]) -> Result<()> {
    let capacity = data.len();
    let end = checked_end(capacity, offset, source.len())?;
    let slot = data.get_mut(offset..end).ok_or(ByteAccessError::TooSmall {
        capacity,
        required: end,
    })?;
    slot.copy_from_slice(source);

    Ok(())
}

/// Fills `len` bytes of `data` starting at `offset` with `value`.
///
/// # Errors
///
/// Returns [`ByteAccessError::Overflow`] when `offset + len` overflows, and
/// [`ByteAccessError::TooSmall`] when `data` is too short.
#[inline]
pub fn fill(data: &mut [u8], offset: usize, len: usize, value: u8) -> Result<()> {
    let capacity = data.len();
    let end = checked_end(capacity, offset, len)?;
    let slot = data.get_mut(offset..end).ok_or(ByteAccessError::TooSmall {
        capacity,
        required: end,
    })?;
    slot.fill(value);

    Ok(())
}

#[inline]
fn checked_end(capacity: usize, offset: usize, size: usize) -> Result<usize> {
    let end = offset.checked_add(size).ok_or(ByteAccessError::Overflow)?;
    if end > capacity {
        return Err(ByteAccessError::TooSmall {
            capacity,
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
    fn byte_writes_at_an_unaligned_offset() {
        // ARRANGE
        let mut data = [0_u8; 4];

        // ACT
        byte(&mut data, 2, 0xAB).unwrap();

        // ASSERT
        assert_eq!(data, [0x00, 0x00, 0xAB, 0x00]);
    }

    #[test]
    fn unsigned_integers_encode_both_endiannesses() {
        // ARRANGE
        let mut data = [0_u8; 60];
        let mut offset = 0_usize;

        // ACT
        u16_le(&mut data, offset, 0x1234).unwrap();
        offset += 2;
        u16_be(&mut data, offset, 0x1234).unwrap();
        offset += 2;
        u32_le(&mut data, offset, 0x1234_5678).unwrap();
        offset += 4;
        u32_be(&mut data, offset, 0x1234_5678).unwrap();
        offset += 4;
        u64_le(&mut data, offset, 0x0123_4567_89AB_CDEF).unwrap();
        offset += 8;
        u64_be(&mut data, offset, 0x0123_4567_89AB_CDEF).unwrap();
        offset += 8;
        u128_le(&mut data, offset, 0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210).unwrap();
        offset += 16;
        u128_be(&mut data, offset, 0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210).unwrap();
        offset += 16;

        // ASSERT
        assert_eq!(offset, 60);
        assert_eq!(&data[0..2], &[0x34, 0x12]);
        assert_eq!(&data[2..4], &[0x12, 0x34]);
        assert_eq!(&data[4..8], &[0x78, 0x56, 0x34, 0x12]);
        assert_eq!(&data[8..12], &[0x12, 0x34, 0x56, 0x78]);
        assert_eq!(
            &data[12..20],
            &[0xEF, 0xCD, 0xAB, 0x89, 0x67, 0x45, 0x23, 0x01]
        );
        assert_eq!(
            &data[20..28],
            &[0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF]
        );
        assert_eq!(
            &data[28..44],
            &[
                0x10, 0x32, 0x54, 0x76, 0x98, 0xBA, 0xDC, 0xFE, 0xEF, 0xCD, 0xAB, 0x89, 0x67, 0x45,
                0x23, 0x01
            ]
        );
        assert_eq!(
            &data[44..60],
            &[
                0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0xFE, 0xDC, 0xBA, 0x98, 0x76, 0x54,
                0x32, 0x10
            ]
        );
    }

    #[test]
    fn signed_integers_encode_both_endiannesses() {
        // ARRANGE
        let mut data = [0_u8; 60];
        let mut offset = 0_usize;

        // ACT
        i16_le(&mut data, offset, -2).unwrap();
        offset += 2;
        i16_be(&mut data, offset, -2).unwrap();
        offset += 2;
        i32_le(&mut data, offset, -2).unwrap();
        offset += 4;
        i32_be(&mut data, offset, -2).unwrap();
        offset += 4;
        i64_le(&mut data, offset, -2).unwrap();
        offset += 8;
        i64_be(&mut data, offset, -2).unwrap();
        offset += 8;
        i128_le(&mut data, offset, -2).unwrap();
        offset += 16;
        i128_be(&mut data, offset, -2).unwrap();
        offset += 16;

        // ASSERT
        assert_eq!(offset, 60);
        assert_eq!(&data[0..2], &[0xFE, 0xFF]);
        assert_eq!(&data[2..4], &[0xFF, 0xFE]);
        assert_eq!(&data[4..8], &[0xFE, 0xFF, 0xFF, 0xFF]);
        assert_eq!(&data[8..12], &[0xFF, 0xFF, 0xFF, 0xFE]);
        assert_eq!(
            &data[12..20],
            &[0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]
        );
        assert_eq!(
            &data[20..28],
            &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFE]
        );
        assert_eq!(
            &data[28..44],
            &[
                0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
                0xFF, 0xFF
            ]
        );
        assert_eq!(
            &data[44..60],
            &[
                0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
                0xFF, 0xFE
            ]
        );
    }

    #[test]
    fn floats_encode_both_endiannesses() {
        // ARRANGE
        let mut data = [0_u8; 24];

        // ACT
        f32_le(&mut data, 0, 1.5).unwrap();
        f32_be(&mut data, 4, 1.5).unwrap();
        f64_le(&mut data, 8, 1.5).unwrap();
        f64_be(&mut data, 16, 1.5).unwrap();

        // ASSERT
        assert_eq!(&data[0..4], &[0x00, 0x00, 0xC0, 0x3F]);
        assert_eq!(&data[4..8], &[0x3F, 0xC0, 0x00, 0x00]);
        assert_eq!(
            &data[8..16],
            &[0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xF8, 0x3F]
        );
        assert_eq!(
            &data[16..24],
            &[0x3F, 0xF8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]
        );
    }

    #[test]
    fn bytes_copies_the_source_into_the_destination() {
        // ARRANGE
        let mut data = [0xAA; 6];
        let source = [0x01, 0x02, 0x03];

        // ACT
        bytes(&mut data, 2, &source).unwrap();

        // ASSERT
        assert_eq!(data, [0xAA, 0xAA, 0x01, 0x02, 0x03, 0xAA]);
    }

    #[test]
    fn fill_writes_the_requested_range() {
        // ARRANGE
        let mut data = [0xAA; 6];

        // ACT
        fill(&mut data, 1, 4, 0x55).unwrap();

        // ASSERT
        assert_eq!(data, [0xAA, 0x55, 0x55, 0x55, 0x55, 0xAA]);
    }

    #[test]
    fn zero_length_writes_succeed_at_the_end() {
        // ARRANGE
        let mut data = [0xAA; 2];

        // ACT
        let results = (bytes(&mut data, 2, &[]), fill(&mut data, 2, 0, 0x00));

        // ASSERT
        assert_eq!(results, (Ok(()), Ok(())));
        assert_eq!(data, [0xAA; 2]);
    }

    #[test]
    fn zero_length_writes_beyond_the_end_report_too_small() {
        // ARRANGE
        let mut data = [0xAA_u8; 2];

        // ACT
        let results = (bytes(&mut data, 3, &[]), fill(&mut data, 3, 0, 0x55));

        // ASSERT
        assert_eq!(
            results,
            (
                Err(ByteAccessError::TooSmall {
                    capacity: 2,
                    required: 3,
                }),
                Err(ByteAccessError::TooSmall {
                    capacity: 2,
                    required: 3,
                }),
            )
        );
        assert_eq!(data, [0xAA; 2]);
    }

    #[test]
    fn failed_writes_leave_the_buffer_untouched() {
        // ARRANGE
        let mut data = [0xAA; 4];

        // ACT
        let results = (
            u32_be(&mut data, 1, 0x1234_5678),
            bytes(&mut data, 3, &[0x01, 0x02]),
            fill(&mut data, 4, 1, 0x55),
            byte(&mut data, 4, 0x01),
        );

        // ASSERT
        assert_eq!(
            results,
            (
                Err(ByteAccessError::TooSmall {
                    capacity: 4,
                    required: 5,
                }),
                Err(ByteAccessError::TooSmall {
                    capacity: 4,
                    required: 5,
                }),
                Err(ByteAccessError::TooSmall {
                    capacity: 4,
                    required: 5,
                }),
                Err(ByteAccessError::TooSmall {
                    capacity: 4,
                    required: 5,
                }),
            )
        );
        assert_eq!(data, [0xAA; 4]);
    }

    #[test]
    fn write_offset_overflow_returns_overflow() {
        // ARRANGE
        let mut data = [0xAA; 4];

        // ACT
        let results = (
            byte(&mut data, usize::MAX, 0x01),
            u16_le(&mut data, usize::MAX, 0x1234),
            bytes(&mut data, usize::MAX, &[0x01]),
            fill(&mut data, usize::MAX, 1, 0x55),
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
        assert_eq!(data, [0xAA; 4]);
    }
}
