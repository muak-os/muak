//! Bounded sequential writer over a mutable byte slice.

use crate::error::{ByteAccessError, Result};
use crate::{Writer, write};

macro_rules! writer_numbers {
    ($($method:ident => $write:ident: $ty:ty;)*) => {
        $(
            #[doc = concat!("Writes a `", stringify!($ty), "` at the current position.")]
            ///
            /// # Errors
            ///
            /// Returns [`ByteAccessError::Overflow`] when the offset arithmetic overflows, and
            /// [`ByteAccessError::TooSmall`] when fewer than the type size bytes remain.
            #[inline]
            pub fn $method(&mut self, value: $ty) -> Result<()> {
                write::$write(self.data, self.offset, value)?;
                self.advance(core::mem::size_of::<$ty>())?;

                Ok(())
            }
        )*
    };
}

impl<'a> Writer<'a> {
    /// Creates a writer positioned at the start of `data`.
    #[inline]
    #[must_use = "a writer must be used to write into the slice"]
    pub const fn new(data: &'a mut [u8]) -> Self {
        Self { data, offset: 0 }
    }

    /// Returns the current offset into the underlying slice.
    #[inline]
    #[must_use = "the writer position tracks how many bytes were written"]
    pub const fn position(&self) -> usize {
        self.offset
    }

    /// Returns the number of writable bytes left.
    #[inline]
    #[must_use = "the remaining capacity bounds further writes"]
    pub const fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.offset)
    }

    /// Returns the prefix of the underlying slice written so far.
    #[inline]
    #[must_use = "the written prefix is the value the caller asked for"]
    pub fn written(&self) -> &[u8] {
        self.data.get(..self.offset).unwrap_or_default()
    }

    /// Writes a single byte at the current position.
    ///
    /// # Errors
    ///
    /// Returns [`ByteAccessError::Overflow`] when the offset arithmetic overflows, and
    /// [`ByteAccessError::TooSmall`] when no bytes remain.
    #[inline]
    pub fn write_u8(&mut self, value: u8) -> Result<()> {
        write::byte(self.data, self.offset, value)?;
        self.advance(1)?;

        Ok(())
    }

    writer_numbers! {
        write_u16_le => u16_le: u16;
        write_u16_be => u16_be: u16;
        write_u32_le => u32_le: u32;
        write_u32_be => u32_be: u32;
        write_u64_le => u64_le: u64;
        write_u64_be => u64_be: u64;
        write_u128_le => u128_le: u128;
        write_u128_be => u128_be: u128;
        write_i16_le => i16_le: i16;
        write_i16_be => i16_be: i16;
        write_i32_le => i32_le: i32;
        write_i32_be => i32_be: i32;
        write_i64_le => i64_le: i64;
        write_i64_be => i64_be: i64;
        write_i128_le => i128_le: i128;
        write_i128_be => i128_be: i128;
        write_f32_le => f32_le: f32;
        write_f32_be => f32_be: f32;
        write_f64_le => f64_le: f64;
        write_f64_be => f64_be: f64;
    }

    /// Writes `bytes` at the current position.
    ///
    /// # Errors
    ///
    /// Returns [`ByteAccessError::Overflow`] when the offset arithmetic overflows, and
    /// [`ByteAccessError::TooSmall`] when fewer than `bytes.len()` bytes remain.
    #[inline]
    pub fn write_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        write::bytes(self.data, self.offset, bytes)?;
        self.advance(bytes.len())?;

        Ok(())
    }

    /// Fills `len` bytes at the current position with `value`.
    ///
    /// # Errors
    ///
    /// Returns [`ByteAccessError::Overflow`] when the offset arithmetic overflows, and
    /// [`ByteAccessError::TooSmall`] when fewer than `len` bytes remain.
    #[inline]
    pub fn fill(&mut self, len: usize, value: u8) -> Result<()> {
        write::fill(self.data, self.offset, len, value)?;
        self.advance(len)?;

        Ok(())
    }

    /// Skips `len` bytes without writing them.
    ///
    /// # Errors
    ///
    /// Returns [`ByteAccessError::Overflow`] when the offset arithmetic overflows, and
    /// [`ByteAccessError::TooSmall`] when fewer than `len` bytes remain.
    #[inline]
    pub fn skip(&mut self, len: usize) -> Result<()> {
        self.advance(len)
    }

    /// Consumes the writer and returns the written prefix of the underlying slice.
    #[inline]
    #[must_use = "the written prefix is the value the caller asked for"]
    pub fn finish(self) -> &'a mut [u8] {
        let Self { data, offset } = self;

        data.get_mut(..offset).unwrap_or_default()
    }

    fn advance(&mut self, len: usize) -> Result<()> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or(ByteAccessError::Overflow)?;
        if end > self.data.len() {
            return Err(ByteAccessError::TooSmall {
                capacity: self.data.len(),
                required: end,
            });
        }
        self.offset = end;

        Ok(())
    }
}
