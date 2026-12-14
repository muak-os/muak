//! ESP image construction from a precomputed layout.

use std::io::{Read, Write};

use fatfs::arena::Scratch;

use crate::VolumeLabel;
use crate::error::{EspError, Result};
use crate::layout::Layout;

/// Builds a complete FAT ESP image from a [`Layout`] by streaming file data from `readers`.
///
/// Readers must be provided in the same order as [`Layout::files`].
///
/// `label` is written to the boot sector, its backup, and the root directory entry. Its content is
/// the caller's responsibility: it is not validated.
///
/// # Errors
///
/// Returns an error when:
/// - The number of readers doesn't match the number of files in the layout
/// - Writing the FAT filesystem fails
pub fn build<'data, W: Write>(
    layout: &Layout<'data>,
    readers: &mut [&'data mut (dyn Read + 'data)],
    writer: &mut W,
    label: VolumeLabel,
) -> Result<()> {
    if readers.len() != layout.files.len() {
        return Err(EspError::Incomplete {
            expected: layout.files.len(),
            actual: readers.len(),
        });
    }

    let mut words = vec![0_u64; Scratch::words_for(&layout.files)];
    let precomputed = fatfs::builder::precompute(
        &layout.files,
        layout.total_size,
        label,
        Scratch::new(&mut words),
    )?;
    fatfs::builder::build(&precomputed, readers, writer)?;

    Ok(())
}
