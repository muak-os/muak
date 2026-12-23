//! Bounded sequential reader over a byte slice.

use crate::error::{ByteAccessError, Result};
use crate::{Reader, read};

macro_rules! reader_numbers {
    ($($method:ident => $read:ident: $ty:ty;)*) => {
        $(
            #[doc = concat!("Reads a `", stringify!($ty), "` at the current position.")]
            ///
            /// # Errors
            ///
            /// Returns [`ByteAccessError::Overflow`] when the offset arithmetic overflows, and
            /// [`ByteAccessError::Truncated`] when fewer than the type size bytes remain.
            #[inline]
            pub fn $method(&mut self) -> Result<$ty> {
                let value = read::$read(self.data, self.offset)?;
                self.advance(core::mem::size_of::<$ty>())?;

                Ok(value)
            }
        )*
    };
}

impl<'a> Reader<'a> {
    /// Creates a reader positioned at the start of `data`.
    #[inline]
    #[must_use = "a reader must be used to read the slice"]
    pub const fn new(data: &'a [u8]) -> Self {
        Self { data, offset: 0 }
    }

    /// Returns the current offset into the underlying slice.
    #[inline]
    #[must_use = "the reader position tracks how many bytes were consumed"]
    pub const fn position(&self) -> usize {
        self.offset
    }

    /// Returns the number of unread bytes.
    #[inline]
    #[must_use = "the remaining byte count bounds further reads"]
    pub const fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.offset)
    }

    /// Returns the unread remainder of the underlying slice.
    #[inline]
    #[must_use = "the unread remainder is the value the caller asked for"]
    pub fn rest(&self) -> &'a [u8] {
        self.data.get(self.offset..).unwrap_or_default()
    }

    /// Reads a single byte at the current position.
    ///
    /// # Errors
    ///
    /// Returns [`ByteAccessError::Overflow`] when the offset arithmetic overflows, and
    /// [`ByteAccessError::Truncated`] when no bytes remain.
    #[inline]
    pub fn read_u8(&mut self) -> Result<u8> {
        let value = read::byte(self.data, self.offset)?;
        self.advance(1)?;

        Ok(value)
    }

    reader_numbers! {
        read_u16_le => u16_le: u16;
        read_u16_be => u16_be: u16;
        read_u32_le => u32_le: u32;
        read_u32_be => u32_be: u32;
        read_u64_le => u64_le: u64;
        read_u64_be => u64_be: u64;
        read_u128_le => u128_le: u128;
        read_u128_be => u128_be: u128;
        read_i16_le => i16_le: i16;
        read_i16_be => i16_be: i16;
        read_i32_le => i32_le: i32;
        read_i32_be => i32_be: i32;
        read_i64_le => i64_le: i64;
        read_i64_be => i64_be: i64;
        read_i128_le => i128_le: i128;
        read_i128_be => i128_be: i128;
        read_f32_le => f32_le: f32;
        read_f32_be => f32_be: f32;
        read_f64_le => f64_le: f64;
        read_f64_be => f64_be: f64;
    }

    /// Reads `len` bytes at the current position and borrows them from the source slice.
    ///
    /// # Errors
    ///
    /// Returns [`ByteAccessError::Overflow`] when the offset arithmetic overflows, and
    /// [`ByteAccessError::Truncated`] when fewer than `len` bytes remain.
    #[inline]
    pub fn read_bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let bytes = read::bytes(self.data, self.offset, len)?;
        self.advance(len)?;

        Ok(bytes)
    }

    /// Copies a fixed-size byte array at the current position.
    ///
    /// # Errors
    ///
    /// Returns [`ByteAccessError::Overflow`] when the offset arithmetic overflows, and
    /// [`ByteAccessError::Truncated`] when fewer than `N` bytes remain.
    #[inline]
    pub fn read_array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let value = read::array::<N>(self.data, self.offset)?;
        self.advance(N)?;

        Ok(value)
    }

    /// Skips `len` bytes without reading them.
    ///
    /// # Errors
    ///
    /// Returns [`ByteAccessError::Overflow`] when the offset arithmetic overflows, and
    /// [`ByteAccessError::Truncated`] when fewer than `len` bytes remain.
    #[inline]
    pub fn skip(&mut self, len: usize) -> Result<()> {
        self.advance(len)
    }

    fn advance(&mut self, len: usize) -> Result<()> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or(ByteAccessError::Overflow)?;
        if end > self.data.len() {
            return Err(ByteAccessError::Truncated {
                available: self.data.len(),
                required: end,
            });
        }
        self.offset = end;

        Ok(())
    }
}
