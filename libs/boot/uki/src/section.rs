//! Locating UKI section file ranges from the PE header bytes.

use core::ops::Range;
use core::str;

use crate::error::{Result, UkiError};
use crate::pe;

/// PE section name for the kernel image.
pub const KERNEL: &str = ".kernel";
/// PE section name for the initramfs.
pub const INITRD: &str = ".initrd";
/// PE section name for the kernel command line.
pub const CMDLINE: &str = ".cmdline";
/// PE section name for the os-release identification data.
pub const OSREL: &str = ".osrel";
/// UKI sections in canonical order.
pub const CANONICAL_ORDER: [&str; 4] = [CMDLINE, INITRD, KERNEL, OSREL];

/// File byte ranges of the canonical UKI sections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locations {
    kernel: Range<u64>,
    initrd: Option<Range<u64>>,
    cmdline: Option<Range<u64>>,
    osrel: Option<Range<u64>>,
}

impl Locations {
    /// Locates the canonical sections in the PE header bytes.
    ///
    /// `header` only needs to hold the PE headers, not the section contents.
    ///
    /// The returned ranges are not checked against the image bytes, [`data`]
    /// reports the ranges that fall outside the image.
    ///
    /// # Errors
    ///
    /// Returns `Err` if the header bytes are not a valid PE64 image, a section
    /// header is malformed, a canonical section is duplicated, or the required
    /// `.kernel` section is missing. The section table only has to fit in
    /// `header`, no section count cap is applied.
    pub fn locate(header: &[u8]) -> Result<Self> {
        let image = parse_header(header)?;
        let data_offset = image.section_data_offset()?;

        let mut kernel = None::<Range<u64>>;
        let mut initrd = None::<Range<u64>>;
        let mut cmdline = None::<Range<u64>>;
        let mut osrel = None::<Range<u64>>;

        for raw in image.sections.as_chunks::<{ pe::SECTION_HEADER_LEN }>().0 {
            record_section(
                raw,
                data_offset,
                &mut kernel,
                &mut initrd,
                &mut cmdline,
                &mut osrel,
            )?;
        }

        Ok(Locations {
            kernel: kernel.ok_or(UkiError::InvalidPe("missing .kernel section"))?,
            initrd,
            cmdline,
            osrel,
        })
    }

    /// File byte range of the `.kernel` section.
    #[must_use = "the caller needs the section range"]
    pub fn kernel(&self) -> Range<u64> {
        self.kernel.clone()
    }

    /// File byte range of the `.initrd` section.
    #[must_use = "the caller needs the section range"]
    pub fn initrd(&self) -> Option<Range<u64>> {
        self.initrd.clone()
    }

    /// File byte range of the `.cmdline` section.
    #[must_use = "the caller needs the section range"]
    pub fn cmdline(&self) -> Option<Range<u64>> {
        self.cmdline.clone()
    }

    /// File byte range of the `.osrel` section.
    #[must_use = "the caller needs the section range"]
    pub fn osrel(&self) -> Option<Range<u64>> {
        self.osrel.clone()
    }

    /// Iterates the located sections in [`CANONICAL_ORDER`].
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, Range<u64>)> + '_ {
        let mut sections = [
            (KERNEL, Some(self.kernel.clone())),
            (CMDLINE, self.cmdline.clone()),
            (INITRD, self.initrd.clone()),
            (OSREL, self.osrel.clone()),
        ];
        sections.sort_by_key(|entry| canonical_rank(entry.0));

        sections
            .into_iter()
            .filter_map(|(name, range)| range.map(|section_range| (name, section_range)))
    }
}

/// Slices the section bytes out of a whole image.
///
/// # Errors
///
/// Returns `Err` if the range cannot be represented as `usize`, is inverted, or
/// falls outside `image`.
pub fn data(image: &[u8], range: Range<u64>) -> Result<&[u8]> {
    let start =
        usize::try_from(range.start).map_err(|_source| UkiError::Overflow("section offset"))?;
    let end = usize::try_from(range.end).map_err(|_source| UkiError::Overflow("section offset"))?;
    if start > end {
        return Err(UkiError::InvalidPe("invalid section range"));
    }

    image
        .get(start..end)
        .ok_or(UkiError::InvalidPe("section data out of bounds"))
}

/// Returns the canonical position of a UKI section name in [`CANONICAL_ORDER`]; unknown names sort last.
#[must_use = "callers need the rank to order the sections"]
pub fn canonical_rank(name: &str) -> usize {
    CANONICAL_ORDER
        .iter()
        .position(|canonical| *canonical == name)
        .unwrap_or(CANONICAL_ORDER.len())
}

/// Maps a raw PE section name to its canonical UKI section name.
///
/// # Errors
///
/// Returns an error when the name is not valid UTF-8.
pub(crate) fn canonical_name(raw: [u8; 8]) -> Result<Option<&'static str>> {
    let text =
        str::from_utf8(&raw).map_err(|_source| UkiError::InvalidPe("invalid section name"))?;

    let name = text.trim_end_matches('\0');

    Ok(CANONICAL_ORDER
        .into_iter()
        .find(|canonical| *canonical == name))
}

fn parse_header(header: &[u8]) -> Result<pe::Image<'_>> {
    if header.len() < 0x40 {
        return Err(UkiError::InvalidPe("file too small"));
    }

    pe::parse_image(header).map_err(|_source| UkiError::InvalidPe("invalid PE format"))
}

fn record_section(
    raw: &[u8],
    data_offset: u64,
    kernel: &mut Option<Range<u64>>,
    initrd: &mut Option<Range<u64>>,
    cmdline: &mut Option<Range<u64>>,
    osrel: &mut Option<Range<u64>>,
) -> Result<()> {
    let section = pe::parse_section(raw)?;
    let Some(name) = canonical_name(section.name)? else {
        return Ok(());
    };
    let Some(range) = file_range(&section, data_offset)? else {
        return Ok(());
    };
    let slot = match name {
        KERNEL => kernel,
        INITRD => initrd,
        CMDLINE => cmdline,
        OSREL => osrel,
        _ => return Err(UkiError::InvalidPe("unexpected UKI section")),
    };
    if slot.replace(range).is_some() {
        return Err(UkiError::InvalidPe("duplicate UKI section"));
    }

    Ok(())
}

fn file_range(section: &pe::Section, data_offset: u64) -> Result<Option<Range<u64>>> {
    if section.virtual_size == 0 {
        return Ok(None);
    }
    if u64::from(section.pointer_to_raw_data) < data_offset {
        return Err(UkiError::InvalidPe(
            "section data precedes the section table",
        ));
    }

    let start = u64::from(section.pointer_to_raw_data);
    let end = start
        .checked_add(u64::from(section.virtual_size))
        .ok_or(UkiError::Overflow("section bounds"))?;

    Ok(Some(start..end))
}
