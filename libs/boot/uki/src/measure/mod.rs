//! Streams UKI section measurement records from a PE image byte source.

mod header;

use std::io::{self, Read};

use sha2::{Digest as _, Sha256};

use crate::error::{Result, UkiError};
use crate::section::{CANONICAL_ORDER, KERNEL, canonical_name};

const PE_SIGNATURE: [u8; 4] = *b"PE\0\0";
const MAX_SECTIONS: usize = 96;
const TABLE_LEN: usize = MAX_SECTIONS * header::SECTION_HEADER_LEN;
const CHUNK_LEN: usize = 4096;
const EMPTY_SECTION: MeasuredSection = MeasuredSection {
    name: "",
    hash: [0; 32],
};

/// Number of canonical UKI sections and the capacity of [`Measured`].
pub const MAX_UKI_SECTIONS: usize = CANONICAL_ORDER.len();

/// One measured UKI section: canonical name and content digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeasuredSection {
    /// Canonical UKI section name.
    pub name: &'static str,
    /// SHA-256 digest of the section content.
    pub hash: [u8; 32],
}

/// Measured UKI sections in section-table order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    sections: [MeasuredSection; MAX_UKI_SECTIONS],
    len: usize,
}

impl Measured {
    /// Returns the measured sections in section-table order.
    #[must_use = "the callers hash the measured sections"]
    pub fn as_slice(&self) -> &[MeasuredSection] {
        self.sections.get(..self.len).unwrap_or_default()
    }

    /// Returns the number of measured sections.
    #[must_use = "the callers size their own records from the measured count"]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns whether no section was measured.
    #[must_use = "the callers check whether the image measured anything"]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(crate) const fn new() -> Self {
        Self {
            sections: [EMPTY_SECTION; MAX_UKI_SECTIONS],
            len: 0,
        }
    }

    pub(crate) fn push(&mut self, section: MeasuredSection) -> Result<()> {
        // `MAX_UKI_SECTIONS` is the number of canonical names, `canonical_name` only
        // yields those and duplicates are rejected first, so this guard is defensive.
        let slot = self
            .sections
            .get_mut(self.len)
            .ok_or(UkiError::InvalidPe("too many UKI sections"))?;
        *slot = section;
        self.len = self.len.saturating_add(1);

        Ok(())
    }
}

/// Reads the measured UKI sections from `source`, in section-table order.
///
/// On success `source` is advanced through the last measured section: it is
/// neither rewound nor left at the end of the image, so a caller that also needs
/// the image bytes has to reopen or rewind the source.
///
/// # Errors
///
/// Returns an error when the image is not a valid PE file, a UKI section is
/// duplicated or missing, or the source cannot be read.
pub fn from_reader<R: Read + ?Sized>(source: &mut R) -> Result<Measured> {
    let mut dos = [0; header::DOS_LEN];
    source.read_exact(&mut dos)?;
    let pe_offset = header::pe_offset(&dos)?;
    let dos_len =
        u64::try_from(dos.len()).map_err(|_source| UkiError::Overflow("DOS header length"))?;
    let header_offset = pe_offset
        .checked_sub(dos_len)
        .ok_or(UkiError::InvalidPe("PE header overlaps the DOS header"))?;
    skip(source, header_offset)?;
    let mut position = pe_offset;

    let mut signature = [0; 4];
    source.read_exact(&mut signature)?;
    if signature != PE_SIGNATURE {
        return Err(UkiError::InvalidPe("missing PE signature"));
    }
    position = advance(position, 4)?;

    let mut raw_coff = [0; 20];
    source.read_exact(&mut raw_coff)?;
    position = advance(position, 20)?;
    let coff = header::parse_coff(&raw_coff)?;
    if coff.count > MAX_SECTIONS {
        return Err(UkiError::InvalidPe("too many PE sections for a UKI"));
    }
    let optional_len = coff.optional_len;
    skip(source, optional_len)?;
    position = advance(position, optional_len)?;

    let table_len = coff
        .count
        .checked_mul(header::SECTION_HEADER_LEN)
        .ok_or(UkiError::Overflow("section table length"))?;
    let mut table = [0; TABLE_LEN];
    let used = table
        .get_mut(..table_len)
        .ok_or(UkiError::Overflow("section table length"))?;
    source.read_exact(used)?;
    position = advance(
        position,
        u64::try_from(table_len).map_err(|_source| UkiError::Overflow("section table length"))?,
    )?;

    let mut records = Measured::new();
    for raw_header in used.as_chunks::<{ header::SECTION_HEADER_LEN }>().0 {
        let section = header::parse_section(raw_header)?;
        let offset = u64::from(section.offset);
        let gap = offset.checked_sub(position).ok_or(UkiError::InvalidPe(
            "section data precedes the current position",
        ))?;
        skip(source, gap)?;
        position = offset;

        if let Some(name) = canonical_name(section.name)?
            && section.content > 0
        {
            push_record(&mut records, source, name, section.content)?;
            position = advance(position, u64::from(section.content))?;
        }
    }

    if !records
        .as_slice()
        .iter()
        .any(|record| record.name == KERNEL)
    {
        return Err(UkiError::InvalidPe("missing .kernel section"));
    }

    Ok(records)
}

fn push_record<R: Read + ?Sized>(
    records: &mut Measured,
    source: &mut R,
    name: &'static str,
    size: u32,
) -> Result<()> {
    if records.as_slice().iter().any(|record| record.name == name) {
        return Err(UkiError::InvalidPe("duplicate UKI section"));
    }
    let hash = hash_content(source, size)?;
    records.push(MeasuredSection { name, hash })
}

fn hash_content<R: Read + ?Sized>(source: &mut R, size: u32) -> Result<[u8; 32]> {
    let mut content = source.take(u64::from(size));
    let mut hasher = Sha256::new();
    let mut chunk = [0; CHUNK_LEN];
    loop {
        let limit = usize::try_from(content.limit())
            .map_err(|_source| UkiError::Overflow("section content length"))?;
        if limit == 0 {
            break;
        }
        let take = limit.min(chunk.len());
        let filled = chunk
            .get_mut(..take)
            .ok_or(UkiError::Overflow("chunk length"))?;
        content.read_exact(filled)?;
        hasher.update(filled);
    }

    let mut hash = [0; 32];
    hash.copy_from_slice(hasher.finalize().as_ref());

    Ok(hash)
}

fn skip<R: Read + ?Sized>(source: &mut R, bytes: u64) -> Result<()> {
    let mut content = source.take(bytes);
    let copied = io::copy(&mut content, &mut io::sink())?;
    if copied != bytes {
        return Err(UkiError::InvalidPe("truncated PE image"));
    }

    Ok(())
}

fn advance(position: u64, bytes: u64) -> Result<u64> {
    position
        .checked_add(bytes)
        .ok_or(UkiError::Overflow("file position"))
}
