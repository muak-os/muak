//! Integration tests for buffered PE metadata extraction.

#[cfg(test)]
mod common;

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use uki::error::UkiError;
    use uki::metadata::{from_reader, parse};

    use crate::common::{
        add_section, add_section_with_virtual_address, build_test_pe, set_section_alignment,
        write_bytes,
    };

    const HEADER_LEN: usize = 0x200;
    const OPT_START: usize = 0x58;
    const SIZE_OF_HEADERS_OFFSET: usize = 0x94;
    const SIZE_OF_OPTIONAL_HEADER_OFFSET: usize = 0x54;

    fn set_size_of_headers(data: &mut [u8], size_of_headers: u32) {
        write_bytes(data, SIZE_OF_HEADERS_OFFSET, &size_of_headers.to_le_bytes());
    }

    fn set_size_of_optional_header(data: &mut [u8], size: u16) {
        write_bytes(data, SIZE_OF_OPTIONAL_HEADER_OFFSET, &size.to_le_bytes());
    }

    fn image_with_size_of_headers(size_of_headers: u32) -> Vec<u8> {
        let mut data = build_test_pe();
        set_size_of_headers(&mut data, size_of_headers);
        data.resize(
            usize::try_from(size_of_headers).expect("size of headers fits usize"),
            0,
        );

        data
    }

    fn image_with_kernel_section() -> Vec<u8> {
        let mut data = build_test_pe();
        add_section_with_virtual_address(&mut data, *b".kernel\0", b"kernel-image", 0x200, 0x1000);
        set_section_alignment(&mut data, 4096);

        data
    }

    #[test]
    fn from_reader_matches_parse() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".kernel\0", b"kernel-image");
        let mut source = data.as_slice();
        let mut header = [0_u8; HEADER_LEN];

        // ACT
        let (used, meta) = from_reader(&mut source, &mut header).expect("read headers");

        // ASSERT
        assert_eq!(meta, parse(&data).expect("parse"));
        assert!(
            used.iter()
                .eq(data.get(..HEADER_LEN).expect("header prefix"))
        );
    }

    #[test]
    fn from_reader_leaves_the_source_after_the_headers() {
        // ARRANGE
        const SENTINEL: u8 = 0xAB;
        let mut data = build_test_pe();
        data.push(SENTINEL);
        let mut source = data.as_slice();
        let mut header = [0_u8; HEADER_LEN];
        let mut trailer = [0_u8; 1];

        // ACT
        let (used, _meta) = from_reader(&mut source, &mut header).expect("read headers");
        source.read_exact(&mut trailer).expect("read sentinel");

        // ASSERT
        assert_eq!(used.len(), HEADER_LEN);
        assert_eq!(trailer, [SENTINEL]);
    }

    #[test]
    fn from_reader_rejects_a_short_buffer() {
        // ARRANGE
        let data = build_test_pe();
        let mut source = data.as_slice();
        let mut header = [0_u8; 256];

        // ACT
        let result = from_reader(&mut source, &mut header);

        // ASSERT
        assert!(matches!(
            result,
            Err(UkiError::BufferTooSmall {
                needed: HEADER_LEN,
                provided: 256
            })
        ));
    }

    #[test]
    fn from_reader_rejects_a_buffer_below_the_headers() {
        // ARRANGE
        let data = image_with_size_of_headers(1024);
        let mut source = data.as_slice();
        let mut header = [0_u8; 768];

        // ACT
        let result = from_reader(&mut source, &mut header);

        // ASSERT
        assert!(matches!(
            result,
            Err(UkiError::BufferTooSmall {
                needed: 1024,
                provided: 768
            })
        ));
    }

    #[test]
    fn from_reader_rejects_a_zero_size_of_headers() {
        // ARRANGE
        const SENTINEL: u8 = 0xCD;
        let mut data = build_test_pe();
        set_size_of_headers(&mut data, 0);
        data.push(SENTINEL);
        let mut source = data.as_slice();
        let mut header = [0_u8; HEADER_LEN];
        let mut trailer = [0_u8; 1];

        // ACT
        let result = from_reader(&mut source, &mut header);
        let read = source.read_exact(&mut trailer);

        // ASSERT
        assert_eq!(
            result.expect_err("zero size of headers").to_string(),
            "invalid PE: invalid size of headers 0"
        );
        assert!(read.is_ok(), "the source stays readable after the error");
        assert_eq!(
            trailer,
            [*data.get(HEADER_LEN).expect("byte after the prefix")],
            "the source must resume right after the 512-byte prefix"
        );
    }

    #[test]
    fn from_reader_reads_a_header_shorter_than_the_prefix() {
        // ARRANGE
        let mut data = build_test_pe();
        set_size_of_headers(&mut data, 496);
        let mut source = data.as_slice();
        let mut header = [0_u8; HEADER_LEN];

        // ACT
        let (used, meta) = from_reader(&mut source, &mut header).expect("read headers");

        // ASSERT
        assert_eq!(used.len(), 496);
        assert_eq!(meta.size_of_headers, 496);
    }

    #[test]
    fn from_reader_reads_a_header_larger_than_the_prefix() {
        // ARRANGE
        let data = image_with_size_of_headers(640);
        let mut source = data.as_slice();
        let mut header = [0_u8; 1024];

        // ACT
        let (used, _meta) = from_reader(&mut source, &mut header).expect("read headers");

        // ASSERT
        assert_eq!(used.len(), 640);
    }

    #[test]
    fn parse_rejects_too_small_buffer() {
        // ARRANGE
        let data = [0_u8; 63];

        // ACT
        let result = parse(&data);

        // ASSERT
        assert!(matches!(result, Err(UkiError::InvalidPe(_))));
    }

    #[test]
    fn parse_rejects_invalid_pe() {
        // ARRANGE
        let data = [0_u8; 256];

        // ACT
        let result = parse(&data);

        // ASSERT
        assert!(matches!(result, Err(UkiError::InvalidPe(_))));
    }

    #[test]
    fn parse_parses_valid_pe64() {
        // ARRANGE
        let buf = image_with_kernel_section();

        // ACT
        let meta = parse(&buf).expect("valid PE should parse");

        // ASSERT
        assert_eq!(meta.file_header_offset, 0x44);
        assert_eq!(meta.optional_header_offset, 88);
        assert_eq!(meta.section_alignment, 4096);
        assert_eq!(meta.file_alignment, 512);
        assert!(meta.size_of_headers > 0);
        assert!(meta.existing_section_count >= 1);
        assert!(meta.last_section_file_end >= meta.size_of_headers);
        assert!(meta.last_section_virtual_end >= meta.size_of_headers);
    }

    #[test]
    fn parse_section_extents() {
        // ARRANGE
        let buf = image_with_kernel_section();

        // ACT
        let meta = parse(&buf).expect("valid PE should parse");

        // ASSERT
        assert_eq!(meta.existing_section_count, 1);
        assert!(meta.last_section_file_end > meta.size_of_headers);
        assert!(meta.last_section_virtual_end > meta.size_of_headers);
    }

    #[test]
    fn metadata_has_data_directory_count() {
        // ARRANGE
        let buf = image_with_kernel_section();

        // ACT
        let meta = parse(&buf).expect("valid PE should parse");

        // ASSERT
        assert_eq!(meta.num_data_directories, 16);
    }

    #[test]
    fn parse_rejects_bad_dos_magic() {
        // ARRANGE
        let mut buf = image_with_kernel_section();
        write_bytes(&mut buf, 0, b"XX");

        // ACT
        let result = parse(&buf);

        // ASSERT
        assert_eq!(
            result.expect_err("bad DOS magic").to_string(),
            "invalid PE: invalid PE format"
        );
    }

    #[test]
    fn parse_rejects_pe32_optional_magic() {
        // ARRANGE
        let mut buf = image_with_kernel_section();
        write_bytes(&mut buf, OPT_START, &0x010B_u16.to_le_bytes());

        // ACT
        let result = parse(&buf);

        // ASSERT
        assert_eq!(
            result.expect_err("32-bit optional header").to_string(),
            "invalid PE: invalid PE format"
        );
    }

    #[test]
    fn parse_rejects_small_optional_header() {
        // ARRANGE
        let mut buf = image_with_kernel_section();
        set_size_of_optional_header(&mut buf, 111);

        // ACT
        let result = parse(&buf);

        // ASSERT
        assert_eq!(
            result.expect_err("optional header below 112").to_string(),
            "invalid PE: invalid PE format"
        );
    }

    #[test]
    fn parse_rejects_section_table_past_the_headers() {
        // ARRANGE
        let buf = image_with_kernel_section();
        let truncated = buf.get(..0x160).expect("truncated header prefix");

        // ACT
        let result = parse(truncated);

        // ASSERT
        assert_eq!(
            result
                .expect_err("section table past the headers")
                .to_string(),
            "invalid PE: invalid PE format"
        );
    }
}
