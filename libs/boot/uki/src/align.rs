//! Rounding of PE sizes and offsets to their alignment.

use crate::error::{Result, UkiError};

/// Rounds `value` up to the nearest multiple of `alignment`.
#[must_use = "callers need the aligned offset to place the section"]
pub const fn to(value: u32, alignment: u32) -> u32 {
    let alignment = if alignment == 0 { 1 } else { alignment };
    let mask = alignment.wrapping_sub(1);

    value.saturating_add(mask) & !mask
}

/// Rounds `value` up to the nearest multiple of `alignment`.
///
/// # Errors
///
/// Returns `Err` if `alignment` is zero or if the result overflows `usize`.
pub fn up(value: usize, alignment: usize) -> Result<usize> {
    let Some(alignment_mask) = alignment.checked_sub(1) else {
        return Err(UkiError::InvalidPe("zero alignment"));
    };
    let adjusted = value
        .checked_add(alignment_mask)
        .ok_or(UkiError::Overflow("alignment"))?;

    Ok(adjusted & !alignment_mask)
}
