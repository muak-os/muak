//! Decodes the PE headers that the UKI measurement walks over.

use core::mem::offset_of;
use core::ops::Range;

use object::pe::{
    IMAGE_SIZEOF_SECTION_HEADER, IMAGE_SIZEOF_SHORT_NAME, ImageFileHeader, ImageSectionHeader,
};

use crate::error::{Result, UkiError};
use crate::metadata::DOS_PE_POINTER_RANGE;

/// Length in bytes of one PE section table entry.
pub(crate) const SECTION_HEADER_LEN: usize = IMAGE_SIZEOF_SECTION_HEADER;
/// Length in bytes of the DOS header up to and including the PE pointer.
pub(crate) const DOS_LEN: usize = DOS_PE_POINTER_RANGE.end;

const SECTION_COUNT_RANGE: Range<usize> =
    offset_of!(ImageFileHeader, number_of_sections)..offset_of!(ImageFileHeader, time_date_stamp);
const OPTIONAL_LEN_RANGE: Range<usize> = offset_of!(ImageFileHeader, size_of_optional_header)
    ..offset_of!(ImageFileHeader, characteristics);
const NAME_RANGE: Range<usize> = offset_of!(ImageSectionHeader, name)..IMAGE_SIZEOF_SHORT_NAME;
const CONTENT_RANGE: Range<usize> =
    offset_of!(ImageSectionHeader, virtual_size)..offset_of!(ImageSectionHeader, virtual_address);
const DATA_OFFSET_RANGE: Range<usize> = offset_of!(ImageSectionHeader, pointer_to_raw_data)
    ..offset_of!(ImageSectionHeader, pointer_to_relocations);

/// Section count and optional header length decoded from the COFF header.
pub(crate) struct Coff {
    pub(crate) count: usize,
    pub(crate) optional_len: u64,
}

/// Section name, content length and content offset decoded from a table entry.
pub(crate) struct Section {
    pub(crate) name: [u8; 8],
    pub(crate) content: u32,
    pub(crate) offset: u32,
}

/// Returns the file offset of the PE header recorded in the DOS header.
pub(crate) fn pe_offset(dos: &[u8]) -> Result<u64> {
    word(dos, DOS_PE_POINTER_RANGE).map(u64::from)
}

/// Decodes the COFF header fields the measurement walk needs.
pub(crate) fn parse_coff(raw: &[u8]) -> Result<Coff> {
    Ok(Coff {
        count: usize::from(word16(raw, SECTION_COUNT_RANGE)?),
        optional_len: u64::from(word16(raw, OPTIONAL_LEN_RANGE)?),
    })
}

/// Decodes one PE section table entry.
pub(crate) fn parse_section(raw: &[u8]) -> Result<Section> {
    let name = raw
        .get(NAME_RANGE)
        .ok_or(UkiError::InvalidPe("truncated section header"))?
        .try_into()
        .map_err(|_source| UkiError::InvalidPe("truncated section header"))?;

    Ok(Section {
        name,
        content: word(raw, CONTENT_RANGE)?,
        offset: word(raw, DATA_OFFSET_RANGE)?,
    })
}

fn word16(bytes: &[u8], range: Range<usize>) -> Result<u16> {
    let raw = bytes
        .get(range)
        .ok_or(UkiError::InvalidPe("truncated PE header"))?;

    Ok(u16::from_le_bytes(raw.try_into().map_err(|_source| {
        UkiError::InvalidPe("truncated PE header")
    })?))
}

fn word(bytes: &[u8], range: Range<usize>) -> Result<u32> {
    let raw = bytes
        .get(range)
        .ok_or(UkiError::InvalidPe("truncated PE header"))?;

    Ok(u32::from_le_bytes(raw.try_into().map_err(|_source| {
        UkiError::InvalidPe("truncated PE header")
    })?))
}
