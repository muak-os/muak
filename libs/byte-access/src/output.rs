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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read;

    #[test]
    fn new_writer_reports_its_initial_state() {
        // ARRANGE
        let mut buffer = [0_u8; 4];

        // ACT
        let writer = Writer::new(&mut buffer);

        // ASSERT
        assert_eq!(writer.position(), 0);
        assert_eq!(writer.remaining(), 4);
        assert_eq!(writer.written(), &[][..]);
    }

    #[test]
    fn writes_every_scalar_in_order() {
        // ARRANGE
        let mut buffer = [0_u8; 145];
        let mut writer = Writer::new(&mut buffer);

        // ACT
        writer.write_u8(0xAB).unwrap();
        writer.write_u16_le(0x1234).unwrap();
        writer.write_u16_be(0x1234).unwrap();
        writer.write_u32_le(0x1234_5678).unwrap();
        writer.write_u32_be(0x1234_5678).unwrap();
        writer.write_u64_le(0x0123_4567_89AB_CDEF).unwrap();
        writer.write_u64_be(0x0123_4567_89AB_CDEF).unwrap();
        writer
            .write_u128_le(0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210)
            .unwrap();
        writer
            .write_u128_be(0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210)
            .unwrap();
        writer.write_i16_le(-2).unwrap();
        writer.write_i16_be(-2).unwrap();
        writer.write_i32_le(-2).unwrap();
        writer.write_i32_be(-2).unwrap();
        writer.write_i64_le(-2).unwrap();
        writer.write_i64_be(-2).unwrap();
        writer.write_i128_le(-2).unwrap();
        writer.write_i128_be(-2).unwrap();
        writer.write_f32_le(1.5).unwrap();
        writer.write_f32_be(1.5).unwrap();
        writer.write_f64_le(1.5).unwrap();
        writer.write_f64_be(1.5).unwrap();
        let written = writer.finish();

        // ASSERT
        assert_eq!(written.len(), 145);
        assert_eq!(read::byte(written, 0).unwrap(), 0xAB);
        assert_eq!(read::u16_le(written, 1).unwrap(), 0x1234);
        assert_eq!(read::u16_be(written, 3).unwrap(), 0x1234);
        assert_eq!(read::u32_le(written, 5).unwrap(), 0x1234_5678);
        assert_eq!(read::u32_be(written, 9).unwrap(), 0x1234_5678);
        assert_eq!(read::u64_le(written, 13).unwrap(), 0x0123_4567_89AB_CDEF);
        assert_eq!(read::u64_be(written, 21).unwrap(), 0x0123_4567_89AB_CDEF);
        assert_eq!(
            read::u128_le(written, 29).unwrap(),
            0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210
        );
        assert_eq!(
            read::u128_be(written, 45).unwrap(),
            0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210
        );
        assert_eq!(read::i16_le(written, 61).unwrap(), -2_i16);
        assert_eq!(read::i16_be(written, 63).unwrap(), -2_i16);
        assert_eq!(read::i32_le(written, 65).unwrap(), -2_i32);
        assert_eq!(read::i32_be(written, 69).unwrap(), -2_i32);
        assert_eq!(read::i64_le(written, 73).unwrap(), -2_i64);
        assert_eq!(read::i64_be(written, 81).unwrap(), -2_i64);
        assert_eq!(read::i128_le(written, 89).unwrap(), -2_i128);
        assert_eq!(read::i128_be(written, 105).unwrap(), -2_i128);
        assert_eq!(
            read::f32_le(written, 121).unwrap().to_bits(),
            1.5_f32.to_bits()
        );
        assert_eq!(
            read::f32_be(written, 125).unwrap().to_bits(),
            1.5_f32.to_bits()
        );
        assert_eq!(
            read::f64_le(written, 129).unwrap().to_bits(),
            1.5_f64.to_bits()
        );
        assert_eq!(
            read::f64_be(written, 137).unwrap().to_bits(),
            1.5_f64.to_bits()
        );
    }

    #[test]
    fn write_bytes_fill_skip_and_written_track_the_prefix() {
        // ARRANGE
        let mut buffer = [0xAA; 8];
        let mut writer = Writer::new(&mut buffer);
        writer.write_u8(0x01).unwrap();

        // ACT
        writer.write_bytes(&[0x02, 0x03]).unwrap();
        writer.fill(2, 0x04).unwrap();
        writer.skip(1).unwrap();
        let position = writer.position();
        let remaining = writer.remaining();

        // ASSERT
        assert_eq!(writer.written(), &[0x01, 0x02, 0x03, 0x04, 0x04, 0xAA]);
        assert_eq!(position, 6);
        assert_eq!(remaining, 2);

        // ACT
        let finished = writer.finish();

        // ASSERT
        assert_eq!(finished, &[0x01, 0x02, 0x03, 0x04, 0x04, 0xAA]);
        assert_eq!(buffer[6..], [0xAA, 0xAA]);
    }

    #[test]
    fn finish_without_writes_returns_an_empty_prefix() {
        // ARRANGE
        let mut buffer = [0xAA; 4];

        // ACT
        let writer = Writer::new(&mut buffer);
        let finished = writer.finish();

        // ASSERT
        assert_eq!(finished, &[][..]);
    }

    #[test]
    fn failed_writes_leave_position_and_buffer_unchanged() {
        // ARRANGE
        let mut buffer = [0xAA; 4];
        let mut writer = Writer::new(&mut buffer);
        writer.write_u8(0x01).unwrap();

        // ACT
        let failed = (
            writer.write_u32_be(0x1234_5678),
            writer.write_bytes(&[0x02, 0x03, 0x04, 0x05]),
            writer.fill(4, 0x55),
            writer.skip(4),
            writer.skip(usize::MAX),
        );
        let position = writer.position();
        let remaining = writer.remaining();
        let written = writer.finish();

        // ASSERT
        assert_eq!(
            failed,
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
                Err(ByteAccessError::Overflow),
            )
        );
        assert_eq!(position, 1);
        assert_eq!(remaining, 3);
        assert_eq!(written, &[0x01]);
        assert_eq!(buffer, [0x01, 0xAA, 0xAA, 0xAA]);
    }

    #[test]
    fn zero_length_operations_succeed_at_the_end() {
        // ARRANGE
        let mut buffer = [0xAA; 2];
        let mut writer = Writer::new(&mut buffer);
        writer.write_u16_le(0x1234).unwrap();

        // ACT
        let results = (
            writer.write_bytes(&[]),
            writer.fill(0, 0x55),
            writer.skip(0),
        );
        let position = writer.position();
        let finished = writer.finish();

        // ASSERT
        assert_eq!(results, (Ok(()), Ok(()), Ok(())));
        assert_eq!(position, 2);
        assert_eq!(finished, &[0x34, 0x12]);
    }
}
