//! Integration tests for the sequential byte writer.

#[cfg(test)]
mod tests {

    #[test]
    fn new_writer_reports_its_initial_state() {
        // ARRANGE
        let mut buffer = [0_u8; 4];

        // ACT
        let writer = byte_access::Writer::new(&mut buffer);

        // ASSERT
        assert_eq!(writer.position(), 0);
        assert_eq!(writer.remaining(), 4);
        assert_eq!(writer.written(), &[][..]);
    }

    #[test]
    fn writes_every_scalar_in_order() {
        // ARRANGE
        let mut buffer = [0_u8; 145];
        let mut writer = byte_access::Writer::new(&mut buffer);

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
        assert_eq!(byte_access::read::byte(written, 0).unwrap(), 0xAB);
        assert_eq!(byte_access::read::u16_le(written, 1).unwrap(), 0x1234);
        assert_eq!(byte_access::read::u16_be(written, 3).unwrap(), 0x1234);
        assert_eq!(byte_access::read::u32_le(written, 5).unwrap(), 0x1234_5678);
        assert_eq!(byte_access::read::u32_be(written, 9).unwrap(), 0x1234_5678);
        assert_eq!(
            byte_access::read::u64_le(written, 13).unwrap(),
            0x0123_4567_89AB_CDEF
        );
        assert_eq!(
            byte_access::read::u64_be(written, 21).unwrap(),
            0x0123_4567_89AB_CDEF
        );
        assert_eq!(
            byte_access::read::u128_le(written, 29).unwrap(),
            0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210
        );
        assert_eq!(
            byte_access::read::u128_be(written, 45).unwrap(),
            0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210
        );
        assert_eq!(byte_access::read::i16_le(written, 61).unwrap(), -2_i16);
        assert_eq!(byte_access::read::i16_be(written, 63).unwrap(), -2_i16);
        assert_eq!(byte_access::read::i32_le(written, 65).unwrap(), -2_i32);
        assert_eq!(byte_access::read::i32_be(written, 69).unwrap(), -2_i32);
        assert_eq!(byte_access::read::i64_le(written, 73).unwrap(), -2_i64);
        assert_eq!(byte_access::read::i64_be(written, 81).unwrap(), -2_i64);
        assert_eq!(byte_access::read::i128_le(written, 89).unwrap(), -2_i128);
        assert_eq!(byte_access::read::i128_be(written, 105).unwrap(), -2_i128);
        assert_eq!(
            byte_access::read::f32_le(written, 121).unwrap().to_bits(),
            1.5_f32.to_bits()
        );
        assert_eq!(
            byte_access::read::f32_be(written, 125).unwrap().to_bits(),
            1.5_f32.to_bits()
        );
        assert_eq!(
            byte_access::read::f64_le(written, 129).unwrap().to_bits(),
            1.5_f64.to_bits()
        );
        assert_eq!(
            byte_access::read::f64_be(written, 137).unwrap().to_bits(),
            1.5_f64.to_bits()
        );
    }

    #[test]
    fn write_bytes_fill_skip_and_written_track_the_prefix() {
        // ARRANGE
        let mut buffer = [0xAA; 8];
        let mut writer = byte_access::Writer::new(&mut buffer);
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
        let writer = byte_access::Writer::new(&mut buffer);
        let finished = writer.finish();

        // ASSERT
        assert_eq!(finished, &[][..]);
    }

    #[test]
    fn failed_writes_leave_position_and_buffer_unchanged() {
        // ARRANGE
        let mut buffer = [0xAA; 4];
        let mut writer = byte_access::Writer::new(&mut buffer);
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
                Err(byte_access::error::ByteAccessError::Overflow),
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
        let mut writer = byte_access::Writer::new(&mut buffer);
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
