//! Integration tests for checked byte-slice read primitives.

#[cfg(test)]
mod tests {

    #[test]
    fn byte_reads_at_an_unaligned_offset() {
        // ARRANGE
        let data = [0x10, 0x20, 0xAB, 0x40];

        // ACT
        let value = byte_access::read::byte(&data, 2).unwrap();

        // ASSERT
        assert_eq!(value, 0xAB);
    }

    #[test]
    fn unsigned_integers_decode_both_endiannesses() {
        // ARRANGE
        let offset = 0_usize;

        // ACT
        let values = (
            byte_access::read::u16_le(&[0x34, 0x12], offset),
            byte_access::read::u16_be(&[0x12, 0x34], offset),
            byte_access::read::u32_le(&[0x78, 0x56, 0x34, 0x12], offset),
            byte_access::read::u32_be(&[0x12, 0x34, 0x56, 0x78], offset),
            byte_access::read::u64_le(&[0xEF, 0xCD, 0xAB, 0x89, 0x67, 0x45, 0x23, 0x01], offset),
            byte_access::read::u64_be(&[0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF], offset),
            byte_access::read::u128_le(
                &[
                    0x10, 0x32, 0x54, 0x76, 0x98, 0xBA, 0xDC, 0xFE, 0xEF, 0xCD, 0xAB, 0x89, 0x67,
                    0x45, 0x23, 0x01,
                ],
                offset,
            ),
            byte_access::read::u128_be(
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
            byte_access::read::i16_le(&[0xFE, 0xFF], offset),
            byte_access::read::i16_be(&[0xFF, 0xFE], offset),
            byte_access::read::i32_le(&[0xFE, 0xFF, 0xFF, 0xFF], offset),
            byte_access::read::i32_be(&[0xFF, 0xFF, 0xFF, 0xFE], offset),
            byte_access::read::i64_le(&[0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF], offset),
            byte_access::read::i64_be(&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFE], offset),
            byte_access::read::i128_le(
                &[
                    0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
                    0xFF, 0xFF, 0xFF,
                ],
                offset,
            ),
            byte_access::read::i128_be(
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
            byte_access::read::f32_le(&[0x00, 0x00, 0xC0, 0x3F], offset).map(f32::to_bits),
            byte_access::read::f32_be(&[0x3F, 0xC0, 0x00, 0x00], offset).map(f32::to_bits),
            byte_access::read::f64_le(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xF8, 0x3F], offset)
                .map(f64::to_bits),
            byte_access::read::f64_be(&[0x3F, 0xF8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00], offset)
                .map(f64::to_bits),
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
        let slice = byte_access::read::bytes(&data, 1, 3).unwrap();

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
            byte_access::read::bytes(&data, 2, 0),
            byte_access::read::array::<0>(&data, 2),
            byte_access::read::bytes(&data, 3, 0),
            byte_access::read::array::<0>(&data, 3),
        );

        // ASSERT
        assert_eq!(
            results,
            (
                Ok(&[][..]),
                Ok([]),
                Err(byte_access::error::ByteAccessError::Truncated {
                    available: 2,
                    required: 3,
                }),
                Err(byte_access::error::ByteAccessError::Truncated {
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
        let array = byte_access::read::array::<3>(&data, 1).unwrap();

        // ASSERT
        assert_eq!(array, [0x02, 0x03, 0x04]);
    }

    #[test]
    fn truncated_reads_report_exact_payloads() {
        // ARRANGE
        let data = [0x01, 0x02, 0x03];

        // ACT
        let results = (
            byte_access::read::byte(&data, 3),
            byte_access::read::u32_be(&data, 1),
            byte_access::read::array::<4>(&data, 0),
            byte_access::read::bytes(&data, 2, 2),
        );

        // ASSERT
        assert_eq!(
            results,
            (
                Err(byte_access::error::ByteAccessError::Truncated {
                    available: 3,
                    required: 4,
                }),
                Err(byte_access::error::ByteAccessError::Truncated {
                    available: 3,
                    required: 5,
                }),
                Err(byte_access::error::ByteAccessError::Truncated {
                    available: 3,
                    required: 4,
                }),
                Err(byte_access::error::ByteAccessError::Truncated {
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
            byte_access::read::byte(&data, usize::MAX),
            byte_access::read::u32_le(&data, usize::MAX),
            byte_access::read::array::<2>(&data, usize::MAX),
            byte_access::read::bytes(&data, usize::MAX, 1),
        );

        // ASSERT
        assert_eq!(
            results,
            (
                Err(byte_access::error::ByteAccessError::Overflow),
                Err(byte_access::error::ByteAccessError::Overflow),
                Err(byte_access::error::ByteAccessError::Overflow),
                Err(byte_access::error::ByteAccessError::Overflow),
            )
        );
    }
}
