//! Metadata extraction from PE image header bytes.

use core::mem::{offset_of, size_of};
use std::io::Read;

use object::pe::{ImageFileHeader, ImageOptionalHeader64};

use crate::error::{Result, UkiError};
use crate::{align, pe};

/// Smallest PE header length accepted by [`from_reader`].
pub const MIN_HEADER_BYTES: usize = 512;

/// Largest PE header length accepted by [`from_reader`].
pub const MAX_HEADER_BYTES: usize = 64 * 1024;

/// Metadata extracted from a PE32+ image header.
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
        data.get(pe::DOS_POINTER_RANGE)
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
/// The probe reads exactly the fixed [`MIN_HEADER_BYTES`] prefix, validates that
/// the declared `size_of_headers` lies within `MIN_HEADER_BYTES..=MAX_HEADER_BYTES`
/// before reading any tail, then reads the remaining header bytes and parses
/// exactly `size_of_headers` bytes.
///
/// On success, `source` is positioned immediately after the `size_of_headers`
/// bytes. On [`UkiError::SizeOfHeaders`], `source` is positioned immediately
/// after the prefix because no tail is read. A tail-capacity
/// [`UkiError::BufferTooSmall`] leaves `source` positioned immediately after the
/// [`MIN_HEADER_BYTES`] prefix because no tail is read.
///
/// # Errors
///
/// Returns [`UkiError::BufferTooSmall`] when `header` is shorter than
/// [`MIN_HEADER_BYTES`] or, for a declared `size_of_headers` within
/// `MIN_HEADER_BYTES..=MAX_HEADER_BYTES`, cannot hold that many bytes,
/// [`UkiError::SizeOfHeaders`] when `size_of_headers` lies outside
/// `MIN_HEADER_BYTES..=MAX_HEADER_BYTES`, [`UkiError::Io`] when the reader
/// fails, [`UkiError::InvalidPe`] when the PE image is malformed, and
/// [`UkiError::Overflow`] when a value does not fit in the target type.
pub fn from_reader<'a, R: Read + ?Sized>(
    source: &mut R,
    header: &'a mut [u8],
) -> Result<(&'a mut [u8], Metadata)> {
    let provided = header.len();
    let prefix = header
        .get_mut(..MIN_HEADER_BYTES)
        .ok_or(UkiError::BufferTooSmall {
            needed: MIN_HEADER_BYTES,
            provided,
        })?;
    source.read_exact(prefix)?;

    let size_of_headers = usize::try_from(peek_size_of_headers(prefix)?)
        .map_err(|_source| UkiError::Overflow("size_of_headers"))?;
    if !(MIN_HEADER_BYTES..=MAX_HEADER_BYTES).contains(&size_of_headers) {
        return Err(UkiError::SizeOfHeaders {
            size: size_of_headers,
            min: MIN_HEADER_BYTES,
            max: MAX_HEADER_BYTES,
        });
    }

    let (used, _rest) =
        header
            .split_at_mut_checked(size_of_headers)
            .ok_or(UkiError::BufferTooSmall {
                needed: size_of_headers,
                provided,
            })?;
    let (_prefix, tail) = used.split_at_mut(MIN_HEADER_BYTES);
    source.read_exact(tail)?;
    let info = parse(used)?;

    Ok((used, info))
}

/// Parses PE metadata from a complete header buffer.
///
/// # Errors
///
/// Returns `Err` if the buffer does not hold a valid PE32+ image, uses invalid
/// alignments, declares a zero `size_of_headers`, or [`UkiError::Overflow`] when
/// a section extent does not fit in a `u32`.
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
