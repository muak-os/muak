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
