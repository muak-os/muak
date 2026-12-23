//! Integration tests for the sequential byte reader.

#[cfg(test)]
mod tests {

    #[test]
    fn new_reader_reports_its_initial_state() {
        // ARRANGE
        let data = [0x01, 0x02, 0x03];

        // ACT
        let reader = byte_access::Reader::new(&data);
        let copy = reader;

        // ASSERT
        assert_eq!(reader.position(), 0);
        assert_eq!(reader.remaining(), 3);
        assert_eq!(reader.rest(), &data);
        assert_eq!(copy, reader);
    }

    #[test]
    fn reads_every_scalar_in_order() {
        // ARRANGE
        let mut buffer = [0_u8; 145];
        let mut writer = byte_access::Writer::new(&mut buffer);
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
        let mut reader = byte_access::Reader::new(written);

        // ACT
        let unsigned = (
            reader.read_u8(),
            reader.read_u16_le(),
            reader.read_u16_be(),
            reader.read_u32_le(),
            reader.read_u32_be(),
            reader.read_u64_le(),
            reader.read_u64_be(),
            reader.read_u128_le(),
            reader.read_u128_be(),
        );
        let signed = (
            reader.read_i16_le(),
            reader.read_i16_be(),
            reader.read_i32_le(),
            reader.read_i32_be(),
            reader.read_i64_le(),
            reader.read_i64_be(),
            reader.read_i128_le(),
            reader.read_i128_be(),
        );
        let floats = (
            reader.read_f32_le().map(f32::to_bits),
            reader.read_f32_be().map(f32::to_bits),
            reader.read_f64_le().map(f64::to_bits),
            reader.read_f64_be().map(f64::to_bits),
        );

        // ASSERT
        assert_eq!(
            unsigned,
            (
                Ok(0xAB_u8),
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
        assert_eq!(
            signed,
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
        assert_eq!(
            floats,
            (
                Ok(1.5_f32.to_bits()),
                Ok(1.5_f32.to_bits()),
                Ok(1.5_f64.to_bits()),
                Ok(1.5_f64.to_bits()),
            )
        );
        assert_eq!(reader.position(), written.len());
        assert_eq!(reader.remaining(), 0);
        assert_eq!(reader.rest(), &[][..]);
    }

    #[test]
    fn read_bytes_returns_slices_tied_to_the_source_lifetime() {
        // ARRANGE
        let data = [0x01, 0x02, 0x03, 0x04];
        let mut reader = byte_access::Reader::new(&data);

        // ACT
        let first = reader.read_bytes(2).unwrap();
        let second = reader.read_bytes(2).unwrap();

        // ASSERT
        assert_eq!(first, &[0x01, 0x02]);
        assert_eq!(second, &[0x03, 0x04]);
        assert_eq!(first.as_ptr(), data[..2].as_ptr());
        assert_eq!(second.as_ptr(), data[2..].as_ptr());
        assert_eq!(reader.position(), 4);
    }

    #[test]
    fn read_array_skip_and_zero_length_reads_advance_correctly() {
        // ARRANGE
        let data = [0x01, 0x02, 0x03, 0x04, 0x05];
        let mut reader = byte_access::Reader::new(&data);

        // ACT
        let prefix = reader.read_u8().unwrap();
        let bytes = reader.read_bytes(2).unwrap();
        let array = reader.read_array::<2>().unwrap();
        let zero_length = (
            reader.read_bytes(0),
            reader.read_array::<0>(),
            reader.skip(0),
        );
        let position = reader.position();

        // ASSERT
        assert_eq!(prefix, 0x01);
        assert_eq!(bytes, &[0x02, 0x03]);
        assert_eq!(array, [0x04, 0x05]);
        assert_eq!(zero_length, (Ok(&[][..]), Ok([]), Ok(())));
        assert_eq!(position, 5);
        assert_eq!(reader.remaining(), 0);

        // ACT
        let beyond = (
            reader.read_bytes(1),
            reader.skip(1),
            reader.read_array::<1>(),
        );
        let final_position = reader.position();

        // ASSERT
        assert_eq!(
            beyond,
            (
                Err(byte_access::error::ByteAccessError::Truncated {
                    available: 5,
                    required: 6,
                }),
                Err(byte_access::error::ByteAccessError::Truncated {
                    available: 5,
                    required: 6,
                }),
                Err(byte_access::error::ByteAccessError::Truncated {
                    available: 5,
                    required: 6,
                }),
            )
        );
        assert_eq!(final_position, 5);
    }

    #[test]
    fn skip_advances_by_the_requested_length() {
        // ARRANGE
        let data = [0x01, 0x02, 0x03, 0x04];
        let mut reader = byte_access::Reader::new(&data);

        // ACT
        let skipped = reader.skip(2);
        let position = reader.position();
        let remaining = reader.remaining();
        let next = reader.read_u8();

        // ASSERT
        assert_eq!(skipped, Ok(()));
        assert_eq!(position, 2);
        assert_eq!(remaining, 2);
        assert_eq!(next, Ok(0x03));
    }

    #[test]
    fn failed_reads_leave_the_position_unchanged() {
        // ARRANGE
        let data = [0x01, 0x02];
        let mut reader = byte_access::Reader::new(&data);
        reader.read_u8().unwrap();

        // ACT
        let failed = (
            reader.read_u16_le(),
            reader.read_bytes(2),
            reader.read_array::<2>(),
            reader.skip(2),
            reader.skip(usize::MAX),
        );
        let position = reader.position();
        let last = reader.read_u8().unwrap();

        // ASSERT
        assert_eq!(
            failed,
            (
                Err(byte_access::error::ByteAccessError::Truncated {
                    available: 2,
                    required: 3,
                }),
                Err(byte_access::error::ByteAccessError::Truncated {
                    available: 2,
                    required: 3,
                }),
                Err(byte_access::error::ByteAccessError::Truncated {
                    available: 2,
                    required: 3,
                }),
                Err(byte_access::error::ByteAccessError::Truncated {
                    available: 2,
                    required: 3,
                }),
                Err(byte_access::error::ByteAccessError::Overflow),
            )
        );
        assert_eq!(position, 1);
        assert_eq!(last, 0x02);
        assert_eq!(reader.position(), 2);
    }
}
