//! Metadata extraction from PE files.

use core::mem::{offset_of, size_of};
use std::io::Read;

use object::pe::{ImageFileHeader, ImageOptionalHeader64};

use crate::error::{Result, UkiError};
use crate::{align, pe};

const PREFIX_LEN: usize = 512;

/// Metadata extracted from a PE file header.
#[derive(Debug, Clone, PartialEq)]
pub struct Metadata {
    /// Offset to the COFF file header.
    pub file_header_offset: usize,
    /// Offset to the optional header.
    pub optional_header_offset: usize,
    /// Offset to the section table.
    pub section_table_offset: usize,
    /// Size of all headers combined.
    pub size_of_headers: u32,
    /// Alignment of sections in memory.
    pub section_alignment: u32,
    /// Alignment of sections in the file.
    pub file_alignment: u32,
    /// File offset of the end of the last section.
    pub last_section_file_end: u32,
    /// Virtual address of the end of the last section.
    pub last_section_virtual_end: u32,
    /// Number of sections in the section table.
    pub existing_section_count: u16,
    /// Number of data directory entries.
    pub num_data_directories: u32,
}

/// Reads `size_of_headers` from raw PE bytes without requiring full parsing.
///
/// # Errors
///
/// Returns `Err` if the buffer is too small to contain `e_lfanew` or the
/// `size_of_headers` field.
pub fn peek_size_of_headers(data: &[u8]) -> Result<u32> {
    let e_lfanew = u32::from_le_bytes(
        data.get(pe::DOS_PE_POINTER_RANGE)
            .and_then(|slice| <[u8; 4]>::try_from(slice).ok())
            .ok_or(UkiError::InvalidPe("missing e_lfanew"))?,
    );
    let pe_offset = usize::try_from(e_lfanew).map_err(|_source| UkiError::Overflow("PE offset"))?;
    let soh_offset = pe_offset
        .checked_add(size_of::<u32>())
        .and_then(|off| off.checked_add(size_of::<ImageFileHeader>()))
        .and_then(|off| off.checked_add(offset_of!(ImageOptionalHeader64, size_of_headers)))
        .ok_or(UkiError::InvalidPe("size_of_headers offset overflow"))?;
    let soh_end = soh_offset
        .checked_add(4)
        .ok_or(UkiError::InvalidPe("size_of_headers range overflow"))?;

    Ok(u32::from_le_bytes(
        data.get(soh_offset..soh_end)
            .and_then(|slice| <[u8; 4]>::try_from(slice).ok())
            .ok_or(UkiError::InvalidPe("size_of_headers out of range"))?,
    ))
}

/// Reads the PE header bytes from `source` into `header` and extracts their metadata.
///
/// `header` must hold at least the 512-byte header prefix and `size_of_headers`
/// bytes in total. On success the returned slice is exactly `size_of_headers`
/// bytes long. The source is consumed up to `max(size_of_headers, 512)` bytes, so
/// it continues right after the returned bytes for every header of at least 512
/// bytes and a caller that also needs the image body keeps reading from there.
///
/// # Errors
///
/// Returns [`UkiError::BufferTooSmall`] when `header` cannot hold the 512-byte
/// prefix or the `size_of_headers` bytes the image declares, [`UkiError::Io`]
/// when the reader fails, and [`UkiError::InvalidPe`] when the PE file is
/// malformed.
pub fn from_reader<'a, R: Read + ?Sized>(
    source: &mut R,
    header: &'a mut [u8],
) -> Result<(&'a mut [u8], Metadata)> {
    let provided = header.len();
    let prefix = header
        .get_mut(..PREFIX_LEN)
        .ok_or(UkiError::BufferTooSmall {
            needed: PREFIX_LEN,
            provided,
        })?;
    source.read_exact(prefix)?;

    let size_of_headers = usize::try_from(peek_size_of_headers(prefix)?)
        .map_err(|_source| UkiError::Overflow("size_of_headers"))?;
    let consumed = if size_of_headers > PREFIX_LEN {
        let tail = header
            .get_mut(PREFIX_LEN..size_of_headers)
            .ok_or(UkiError::BufferTooSmall {
                needed: size_of_headers,
                provided,
            })?;
        source.read_exact(tail)?;
        size_of_headers
    } else if size_of_headers == 0 {
        // Parsing the read prefix keeps the reported error at "size of headers 0".
        PREFIX_LEN
    } else {
        size_of_headers
    };

    let (used, _rest) = header
        .split_at_mut_checked(consumed)
        .ok_or(UkiError::BufferTooSmall {
            needed: consumed,
            provided,
        })?;
    let info = parse(used)?;

    Ok((used, info))
}

/// Parses PE metadata from a complete header buffer.
///
/// # Errors
///
/// Returns `Err` if the buffer is not a valid PE64 file, uses invalid
/// alignments, or declares a zero `size_of_headers`.
pub fn parse(data: &[u8]) -> Result<Metadata> {
    if data.len() < 0x40 {
        return Err(UkiError::InvalidPe("file too small"));
    }

    let image =
        pe::parse_image(data).map_err(|_source| UkiError::InvalidPe("invalid PE format"))?;

    let file_header_offset = image
        .pe_offset
        .checked_add(size_of::<u32>())
        .ok_or(UkiError::Overflow("file header offset"))?;

    let section_alignment = image.section_alignment;
    let file_alignment = image.file_alignment;
    let size_of_headers = image.size_of_headers;
    if section_alignment == 0 || !section_alignment.is_power_of_two() {
        return Err(UkiError::InvalidPe("invalid section alignment"));
    }
    if file_alignment == 0 || !file_alignment.is_power_of_two() {
        return Err(UkiError::InvalidPe("invalid file alignment"));
    }
    if size_of_headers == 0 {
        return Err(UkiError::InvalidPe("invalid size of headers 0"));
    }

    let mut last_section_file_end = size_of_headers;
    let mut last_section_virtual_end = size_of_headers;

    let entries = image.sections.as_chunks::<{ pe::SECTION_HEADER_LEN }>().0;
    for raw in entries {
        let section = pe::parse_section(raw)?;
        if section.pointer_to_raw_data != 0 && section.size_of_raw_data != 0 {
            let file_end = section
                .pointer_to_raw_data
                .checked_add(section.size_of_raw_data)
                .ok_or(UkiError::Overflow("section file end"))?;
            last_section_file_end = last_section_file_end.max(file_end);
        }

        let aligned_vsize = align::to(section.virtual_size, section_alignment);
        let vend = section
            .virtual_address
            .checked_add(aligned_vsize)
            .ok_or(UkiError::Overflow("section virtual end"))?;
        last_section_virtual_end = last_section_virtual_end.max(vend);
    }

    let section_count = entries
        .len()
        .try_into()
        .map_err(|_source| UkiError::Overflow("section count"))?;

    Ok(Metadata {
        file_header_offset,
        optional_header_offset: image.optional_header_offset,
        section_table_offset: image.section_table_offset,
        size_of_headers,
        section_alignment,
        file_alignment,
        last_section_file_end,
        last_section_virtual_end,
        existing_section_count: section_count,
        num_data_directories: image.num_data_directories,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPT_START: usize = 88;
    const FILE_HEADER_SIZE_OF_OPTIONAL_OFFSET: usize = 0x54;

    fn write_bytes(buf: &mut [u8], offset: usize, data: &[u8]) {
        let end = offset
            .checked_add(data.len())
            .expect("write_bytes offset overflow");
        buf.get_mut(offset..end)
            .expect("write_bytes range")
            .copy_from_slice(data);
    }

    fn write_u16(buf: &mut [u8], offset: usize, value: u16) {
        write_bytes(buf, offset, &value.to_le_bytes());
    }

    fn write_u32(buf: &mut [u8], offset: usize, value: u32) {
        write_bytes(buf, offset, &value.to_le_bytes());
    }

    fn build_minimal_pe64() -> Vec<u8> {
        let file_alignment = 512_u32;
        let opt_start = OPT_START;
        let section_start = opt_start.checked_add(240).expect("section start");
        let headers_raw = section_start.checked_add(40).expect("headers raw");
        let headers_aligned = u32::try_from(headers_raw)
            .ok()
            .and_then(|value| value.div_ceil(file_alignment).checked_mul(file_alignment))
            .expect("headers aligned");
        let file_alignment_usize = usize::try_from(file_alignment).expect("file align usize");
        let total = usize::try_from(headers_aligned)
            .ok()
            .and_then(|value| value.checked_add(file_alignment_usize))
            .expect("total size");

        let mut buf = vec![0_u8; total];
        write_bytes(&mut buf, 0, b"MZ");
        write_u32(&mut buf, 0x3C, 0x40);
        write_bytes(&mut buf, 0x40, b"PE\0\0");
        write_u16(&mut buf, 0x44, 0x8664);
        write_u16(&mut buf, 0x46, 1);
        write_u16(&mut buf, 0x54, 240);
        write_u16(&mut buf, 0x56, 0x0222);
        write_u16(&mut buf, opt_start, 0x020B);
        write_u32(
            &mut buf,
            opt_start.checked_add(32).expect("section align offset"),
            4096,
        );
        write_u32(
            &mut buf,
            opt_start.checked_add(36).expect("file align offset"),
            file_alignment,
        );
        write_u32(
            &mut buf,
            opt_start.checked_add(60).expect("headers size offset"),
            headers_aligned,
        );
        write_u16(
            &mut buf,
            opt_start.checked_add(68).expect("image version offset"),
            10,
        );
        write_u32(
            &mut buf,
            opt_start.checked_add(108).expect("data dirs offset"),
            16,
        );
        write_bytes(&mut buf, section_start, b".text");
        write_u32(
            &mut buf,
            section_start.checked_add(8).expect("virtual size offset"),
            file_alignment,
        );
        write_u32(
            &mut buf,
            section_start.checked_add(12).expect("virtual addr offset"),
            4096,
        );
        write_u32(
            &mut buf,
            section_start.checked_add(16).expect("raw size offset"),
            file_alignment,
        );
        write_u32(
            &mut buf,
            section_start.checked_add(20).expect("raw ptr offset"),
            headers_aligned,
        );
        write_u32(
            &mut buf,
            section_start
                .checked_add(36)
                .expect("characteristics offset"),
            0x6000_0020,
        );

        buf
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
        let buf = build_minimal_pe64();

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
        let buf = build_minimal_pe64();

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
        let buf = build_minimal_pe64();

        // ACT
        let meta = parse(&buf).expect("valid PE should parse");

        // ASSERT
        assert_eq!(meta.num_data_directories, 16);
    }

    #[test]
    fn parse_rejects_bad_dos_magic() {
        // ARRANGE
        let mut buf = build_minimal_pe64();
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
        let mut buf = build_minimal_pe64();
        write_u16(&mut buf, OPT_START, 0x010B);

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
        let mut buf = build_minimal_pe64();
        // 111 is one byte below size_of::<ImageOptionalHeader64>(), so the
        // optional header length check rejects it before the data directories.
        write_u16(&mut buf, FILE_HEADER_SIZE_OF_OPTIONAL_OFFSET, 111);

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
        let buf = build_minimal_pe64();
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
