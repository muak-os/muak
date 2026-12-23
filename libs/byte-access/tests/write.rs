//! Integration tests for checked byte-slice write primitives.

#[cfg(test)]
mod tests {

    #[test]
    fn byte_writes_at_an_unaligned_offset() {
        // ARRANGE
        let mut data = [0_u8; 4];

        // ACT
        byte_access::write::byte(&mut data, 2, 0xAB).unwrap();

        // ASSERT
        assert_eq!(data, [0x00, 0x00, 0xAB, 0x00]);
    }

    #[test]
    fn unsigned_integers_encode_both_endiannesses() {
        // ARRANGE
        let mut data = [0_u8; 60];
        let mut offset = 0_usize;

        // ACT
        byte_access::write::u16_le(&mut data, offset, 0x1234).unwrap();
        offset += 2;
        byte_access::write::u16_be(&mut data, offset, 0x1234).unwrap();
        offset += 2;
        byte_access::write::u32_le(&mut data, offset, 0x1234_5678).unwrap();
        offset += 4;
        byte_access::write::u32_be(&mut data, offset, 0x1234_5678).unwrap();
        offset += 4;
        byte_access::write::u64_le(&mut data, offset, 0x0123_4567_89AB_CDEF).unwrap();
        offset += 8;
        byte_access::write::u64_be(&mut data, offset, 0x0123_4567_89AB_CDEF).unwrap();
        offset += 8;
        byte_access::write::u128_le(&mut data, offset, 0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210)
            .unwrap();
        offset += 16;
        byte_access::write::u128_be(&mut data, offset, 0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210)
            .unwrap();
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
        byte_access::write::i16_le(&mut data, offset, -2).unwrap();
        offset += 2;
        byte_access::write::i16_be(&mut data, offset, -2).unwrap();
        offset += 2;
        byte_access::write::i32_le(&mut data, offset, -2).unwrap();
        offset += 4;
        byte_access::write::i32_be(&mut data, offset, -2).unwrap();
        offset += 4;
        byte_access::write::i64_le(&mut data, offset, -2).unwrap();
        offset += 8;
        byte_access::write::i64_be(&mut data, offset, -2).unwrap();
        offset += 8;
        byte_access::write::i128_le(&mut data, offset, -2).unwrap();
        offset += 16;
        byte_access::write::i128_be(&mut data, offset, -2).unwrap();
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
        byte_access::write::f32_le(&mut data, 0, 1.5).unwrap();
        byte_access::write::f32_be(&mut data, 4, 1.5).unwrap();
        byte_access::write::f64_le(&mut data, 8, 1.5).unwrap();
        byte_access::write::f64_be(&mut data, 16, 1.5).unwrap();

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
        byte_access::write::bytes(&mut data, 2, &source).unwrap();

        // ASSERT
        assert_eq!(data, [0xAA, 0xAA, 0x01, 0x02, 0x03, 0xAA]);
    }

    #[test]
    fn fill_writes_the_requested_range() {
        // ARRANGE
        let mut data = [0xAA; 6];

        // ACT
        byte_access::write::fill(&mut data, 1, 4, 0x55).unwrap();

        // ASSERT
        assert_eq!(data, [0xAA, 0x55, 0x55, 0x55, 0x55, 0xAA]);
    }

    #[test]
    fn zero_length_writes_succeed_at_the_end() {
        // ARRANGE
        let mut data = [0xAA; 2];

        // ACT
        let results = (
            byte_access::write::bytes(&mut data, 2, &[]),
            byte_access::write::fill(&mut data, 2, 0, 0x00),
        );

        // ASSERT
        assert_eq!(results, (Ok(()), Ok(())));
        assert_eq!(data, [0xAA; 2]);
    }

    #[test]
    fn zero_length_writes_beyond_the_end_report_too_small() {
        // ARRANGE
        let mut data = [0xAA_u8; 2];

        // ACT
        let results = (
            byte_access::write::bytes(&mut data, 3, &[]),
            byte_access::write::fill(&mut data, 3, 0, 0x55),
        );

        // ASSERT
        assert_eq!(
            results,
            (
                Err(byte_access::error::ByteAccessError::TooSmall {
                    capacity: 2,
                    required: 3,
                }),
                Err(byte_access::error::ByteAccessError::TooSmall {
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
            byte_access::write::u32_be(&mut data, 1, 0x1234_5678),
            byte_access::write::bytes(&mut data, 3, &[0x01, 0x02]),
            byte_access::write::fill(&mut data, 4, 1, 0x55),
            byte_access::write::byte(&mut data, 4, 0x01),
        );

        // ASSERT
        assert_eq!(
            results,
            (
                Err(byte_access::error::ByteAccessError::TooSmall {
                    capacity: 4,
                    required: 5,
                }),
                Err(byte_access::error::ByteAccessError::TooSmall {
                    capacity: 4,
                    required: 5,
                }),
                Err(byte_access::error::ByteAccessError::TooSmall {
                    capacity: 4,
                    required: 5,
                }),
                Err(byte_access::error::ByteAccessError::TooSmall {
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
            byte_access::write::byte(&mut data, usize::MAX, 0x01),
            byte_access::write::u16_le(&mut data, usize::MAX, 0x1234),
            byte_access::write::bytes(&mut data, usize::MAX, &[0x01]),
            byte_access::write::fill(&mut data, usize::MAX, 1, 0x55),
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
        assert_eq!(data, [0xAA; 4]);
    }
}
