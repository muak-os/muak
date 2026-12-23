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
