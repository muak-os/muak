//! Decodes the PE headers that the UKI measurement and metadata paths read.

use core::mem::{offset_of, size_of};
use core::ops::Range;
use std::io::{self, Read};

use object::pe::{
    IMAGE_DOS_SIGNATURE, IMAGE_NT_OPTIONAL_HDR64_MAGIC, IMAGE_NT_SIGNATURE,
    IMAGE_SIZEOF_SECTION_HEADER, IMAGE_SIZEOF_SHORT_NAME, ImageDataDirectory, ImageFileHeader,
    ImageOptionalHeader64, ImageSectionHeader,
};

use crate::error::{Result, UkiError};

/// Length in bytes of one PE section table entry.
pub(crate) const SECTION_HEADER_LEN: usize = IMAGE_SIZEOF_SECTION_HEADER;
/// Length in bytes of the DOS header up to and including the PE pointer.
pub(crate) const DOS_LEN: usize = DOS_PE_POINTER_RANGE.end;
/// Byte range of the PE header pointer (`e_lfanew`) within the DOS header.
pub(crate) const DOS_PE_POINTER_RANGE: Range<usize> =
    DOS_PE_POINTER_OFFSET..DOS_PE_POINTER_OFFSET + size_of::<u32>();

const DOS_PE_POINTER_OFFSET: usize = 0x3C;
const DOS_MAGIC_RANGE: Range<usize> = 0..size_of::<u16>();
const SECTION_COUNT_RANGE: Range<usize> =
    offset_of!(ImageFileHeader, number_of_sections)..offset_of!(ImageFileHeader, time_date_stamp);
const OPTIONAL_LEN_RANGE: Range<usize> = offset_of!(ImageFileHeader, size_of_optional_header)
    ..offset_of!(ImageFileHeader, characteristics);
const MAGIC_RANGE: Range<usize> = offset_of!(ImageOptionalHeader64, magic)
    ..offset_of!(ImageOptionalHeader64, major_linker_version);
const SECTION_ALIGNMENT_RANGE: Range<usize> = offset_of!(ImageOptionalHeader64, section_alignment)
    ..offset_of!(ImageOptionalHeader64, file_alignment);
const FILE_ALIGNMENT_RANGE: Range<usize> = offset_of!(ImageOptionalHeader64, file_alignment)
    ..offset_of!(ImageOptionalHeader64, major_operating_system_version);
const SIZE_OF_HEADERS_RANGE: Range<usize> = offset_of!(ImageOptionalHeader64, size_of_headers)
    ..offset_of!(ImageOptionalHeader64, check_sum);
const DIRECTORY_COUNT_RANGE: Range<usize> =
    offset_of!(ImageOptionalHeader64, number_of_rva_and_sizes)..size_of::<ImageOptionalHeader64>();
const NAME_RANGE: Range<usize> = 0..IMAGE_SIZEOF_SHORT_NAME;
const VIRTUAL_SIZE_RANGE: Range<usize> =
    offset_of!(ImageSectionHeader, virtual_size)..offset_of!(ImageSectionHeader, virtual_address);
const VIRTUAL_ADDRESS_RANGE: Range<usize> = offset_of!(ImageSectionHeader, virtual_address)
    ..offset_of!(ImageSectionHeader, size_of_raw_data);
const SIZE_OF_RAW_DATA_RANGE: Range<usize> = offset_of!(ImageSectionHeader, size_of_raw_data)
    ..offset_of!(ImageSectionHeader, pointer_to_raw_data);
const RAW_DATA_POINTER_RANGE: Range<usize> = offset_of!(ImageSectionHeader, pointer_to_raw_data)
    ..offset_of!(ImageSectionHeader, pointer_to_relocations);

/// Section count and optional header length decoded from the COFF header.
pub(crate) struct Coff {
    /// Number of section table entries.
    pub(crate) count: usize,
    /// Length in bytes of the optional header.
    pub(crate) optional_len: u64,
}

/// Section name, extents and file offset decoded from a table entry.
pub(crate) struct Section {
    /// Raw section name, zero padded.
    pub(crate) name: [u8; 8],
    /// Size of the section in memory before alignment.
    pub(crate) virtual_size: u32,
    /// Address the section is mapped at in memory.
    pub(crate) virtual_address: u32,
    /// Size of the section in the file, aligned to the file alignment.
    pub(crate) size_of_raw_data: u32,
    /// File offset of the section content.
    pub(crate) pointer_to_raw_data: u32,
}

/// PE32+ image header with the structure validated against `data`.
pub(crate) struct Image<'a> {
    /// File offset of the PE signature.
    pub(crate) pe_offset: usize,
    /// File offset of the optional header.
    pub(crate) optional_header_offset: usize,
    /// File offset of the section table.
    pub(crate) section_table_offset: usize,
    /// Alignment of sections in memory.
    pub(crate) section_alignment: u32,
    /// Alignment of sections in the file.
    pub(crate) file_alignment: u32,
    /// Size of all headers combined.
    pub(crate) size_of_headers: u32,
    /// Number of data directory entries declared by the optional header.
    pub(crate) num_data_directories: u32,
    /// Raw section table entries, `count * SECTION_HEADER_LEN` bytes long.
    pub(crate) sections: &'a [u8],
}

impl Image<'_> {
    /// Returns the first file offset that may hold section data.
    ///
    /// Everything below the end of the section table is PE header bytes.
    ///
    /// # Errors
    ///
    /// Returns `Err` if the end of the section table is out of range.
    pub(crate) fn section_data_offset(&self) -> Result<u64> {
        let end = self
            .section_table_offset
            .checked_add(self.sections.len())
            .ok_or(UkiError::Overflow("section table end"))?;

        u64::try_from(end).map_err(|_source| UkiError::Overflow("section data offset"))
    }
}

/// Returns the file offset of the NT headers recorded in the DOS header.
pub(crate) fn nt_headers_offset(dos: &[u8]) -> Result<u64> {
    let offset = u32::from_le_bytes(word(dos, DOS_PE_POINTER_RANGE)?);

    Ok(u64::from(offset))
}

/// Decodes the COFF header fields the measurement walk needs.
pub(crate) fn parse_coff(raw: &[u8]) -> Result<Coff> {
    Ok(Coff {
        count: usize::from(u16::from_le_bytes(word(raw, SECTION_COUNT_RANGE)?)),
        optional_len: u64::from(u16::from_le_bytes(word(raw, OPTIONAL_LEN_RANGE)?)),
    })
}

/// Decodes one PE section table entry.
pub(crate) fn parse_section(raw: &[u8]) -> Result<Section> {
    let name = word::<IMAGE_SIZEOF_SHORT_NAME>(raw, NAME_RANGE)
        .map_err(|_source| UkiError::InvalidPe("truncated section header"))?;

    Ok(Section {
        name,
        virtual_size: u32::from_le_bytes(word(raw, VIRTUAL_SIZE_RANGE)?),
        virtual_address: u32::from_le_bytes(word(raw, VIRTUAL_ADDRESS_RANGE)?),
        size_of_raw_data: u32::from_le_bytes(word(raw, SIZE_OF_RAW_DATA_RANGE)?),
        pointer_to_raw_data: u32::from_le_bytes(word(raw, RAW_DATA_POINTER_RANGE)?),
    })
}

/// Decodes and validates the PE32+ image header in `data`.
pub(crate) fn parse_image(data: &[u8]) -> Result<Image<'_>> {
    let dos = data
        .get(..DOS_LEN)
        .ok_or(UkiError::InvalidPe("truncated DOS header"))?;
    if u16::from_le_bytes(word(dos, DOS_MAGIC_RANGE)?) != IMAGE_DOS_SIGNATURE {
        return Err(UkiError::InvalidPe("missing DOS signature"));
    }

    let pe_offset = usize::try_from(nt_headers_offset(dos)?)
        .map_err(|_source| UkiError::Overflow("PE offset"))?;
    let signature_end = pe_offset
        .checked_add(size_of::<u32>())
        .ok_or(UkiError::Overflow("PE signature offset"))?;
    if word(data, pe_offset..signature_end)? != IMAGE_NT_SIGNATURE.to_le_bytes() {
        return Err(UkiError::InvalidPe("missing PE signature"));
    }

    let optional_header_offset = signature_end
        .checked_add(size_of::<ImageFileHeader>())
        .ok_or(UkiError::Overflow("optional header offset"))?;
    let coff = parse_coff(
        data.get(signature_end..optional_header_offset)
            .ok_or(UkiError::InvalidPe("truncated COFF header"))?,
    )?;
    let optional_len = usize::try_from(coff.optional_len)
        .map_err(|_source| UkiError::Overflow("optional header length"))?;
    let optional_end = optional_header_offset
        .checked_add(optional_len)
        .ok_or(UkiError::Overflow("optional header end"))?;
    let optional = data
        .get(optional_header_offset..optional_end)
        .ok_or(UkiError::InvalidPe("truncated optional header"))?;

    if u16::from_le_bytes(word(optional, MAGIC_RANGE)?) != IMAGE_NT_OPTIONAL_HDR64_MAGIC {
        return Err(UkiError::InvalidPe("invalid optional header magic"));
    }
    let minimum_len = size_of::<ImageOptionalHeader64>();
    if optional_len < minimum_len {
        return Err(UkiError::InvalidPe("optional header size too small"));
    }

    let directories = optional
        .get(minimum_len..)
        .ok_or(UkiError::InvalidPe("truncated optional header"))?;
    let num_data_directories = u32::from_le_bytes(word(optional, DIRECTORY_COUNT_RANGE)?);
    let directory_len = usize::try_from(num_data_directories)
        .ok()
        .and_then(|count| count.checked_mul(size_of::<ImageDataDirectory>()))
        .ok_or(UkiError::Overflow("data directory length"))?;
    if directory_len > directories.len() {
        return Err(UkiError::InvalidPe(
            "data directories exceed the optional header",
        ));
    }

    let section_len = coff
        .count
        .checked_mul(SECTION_HEADER_LEN)
        .ok_or(UkiError::Overflow("section table length"))?;
    let section_table_end = optional_end
        .checked_add(section_len)
        .ok_or(UkiError::Overflow("section table end"))?;
    let sections = data
        .get(optional_end..section_table_end)
        .ok_or(UkiError::InvalidPe("truncated section table"))?;

    Ok(Image {
        pe_offset,
        optional_header_offset,
        section_table_offset: optional_end,
        section_alignment: u32::from_le_bytes(word(optional, SECTION_ALIGNMENT_RANGE)?),
        file_alignment: u32::from_le_bytes(word(optional, FILE_ALIGNMENT_RANGE)?),
        size_of_headers: u32::from_le_bytes(word(optional, SIZE_OF_HEADERS_RANGE)?),
        num_data_directories,
        sections,
    })
}

/// Advances `position` by `bytes`, rejecting overflow.
pub(crate) fn advance(position: u64, bytes: u64) -> Result<u64> {
    position
        .checked_add(bytes)
        .ok_or(UkiError::Overflow("file position"))
}

/// Consumes `bytes` from `source`, rejecting a truncated stream.
pub(crate) fn skip<R: Read + ?Sized>(source: &mut R, bytes: u64) -> Result<()> {
    let mut content = source.take(bytes);
    let copied = io::copy(&mut content, &mut io::sink())?;
    if copied != bytes {
        return Err(UkiError::InvalidPe("truncated PE image"));
    }

    Ok(())
}

fn word<const N: usize>(bytes: &[u8], range: Range<usize>) -> Result<[u8; N]> {
    let raw = bytes
        .get(range)
        .ok_or(UkiError::InvalidPe("truncated PE header"))?;

    raw.try_into()
        .map_err(|_source| UkiError::InvalidPe("truncated PE header"))
}
