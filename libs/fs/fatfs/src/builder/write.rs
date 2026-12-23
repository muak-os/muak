//! Streaming writers for the FAT image.

#[cfg(feature = "alloc")]
use alloc::io::Read;
use core::io::Write;

use crate::error::{FatError, Result};
#[cfg(feature = "alloc")]
use crate::types::DATA_ALIGN_BYTES;
use crate::types::{BACKUP_BOOT_SECTOR, Precomputed, SECTOR_SIZE, image_overflow};
use crate::units::SectorCount;
use crate::{boot, dir, sector, table};

/// Writer that tracks how many bytes reached the sink.
pub(crate) struct CountWriter<W: Write> {
    pub(crate) inner: W,
    pub(crate) written: u64,
}

impl<W: Write> Write for CountWriter<W> {
    fn write(&mut self, buf: &[u8]) -> core::io::Result<usize> {
        let count = self.inner.write(buf)?;
        let step = u64::try_from(count)
            .map_err(|_conversion_error| core::io::Error::from(core::io::ErrorKind::Other))?;
        self.written = self
            .written
            .checked_add(step)
            .ok_or_else(|| core::io::Error::from(core::io::ErrorKind::Other))?;

        Ok(count)
    }

    fn flush(&mut self) -> core::io::Result<()> {
        self.inner.flush()
    }
}

/// Writes the boot sector, both FAT copies and the directory entries.
pub(crate) fn metadata<'w, W: Write>(
    writer: &'w mut W,
    precomputed: &Precomputed<'_, '_>,
) -> Result<CountWriter<&'w mut W>> {
    let mut counted = CountWriter {
        inner: writer,
        written: 0,
    };
    boot_sector(&mut counted, precomputed)?;
    table::emit(&mut counted, &precomputed.cluster_map, &precomputed.layout)?;
    table::emit(&mut counted, &precomputed.cluster_map, &precomputed.layout)?;
    dir_entries(&mut counted, precomputed)?;

    Ok(counted)
}

/// Writes the reserved region: boot sector, `FSInfo`, padding and the boot sector backup.
pub(crate) fn boot_sector<W: Write>(
    writer: &mut W,
    precomputed: &Precomputed<'_, '_>,
) -> Result<()> {
    let boot = boot::sector(&precomputed.layout, precomputed.label)?;
    writer.write_all(&boot)?;
    writer.write_all(&boot::fsinfo(precomputed.fs_info)?)?;
    let before_backup = u64::from(BACKUP_BOOT_SECTOR)
        .checked_sub(2)
        .ok_or_else(image_overflow)?;
    let before_backup = SectorCount::new(before_backup)
        .checked_mul(SECTOR_SIZE)
        .ok_or_else(image_overflow)?;
    sector::write_zeros(writer, before_backup)?;
    writer.write_all(&boot)?;
    let backup_end = u64::from(BACKUP_BOOT_SECTOR)
        .checked_add(1)
        .ok_or_else(image_overflow)?;
    let after_backup = precomputed
        .layout
        .reserved_sectors
        .checked_sub(SectorCount::new(backup_end))
        .ok_or_else(image_overflow)?
        .checked_mul(SECTOR_SIZE)
        .ok_or_else(image_overflow)?;
    sector::write_zeros(writer, after_backup)?;

    Ok(())
}

/// Writes every directory cluster, padded to its allocated cluster count.
pub(crate) fn dir_entries<W: Write>(
    writer: &mut W,
    precomputed: &Precomputed<'_, '_>,
) -> Result<()> {
    let cluster_bytes = precomputed
        .layout
        .spc
        .checked_mul(SECTOR_SIZE)
        .filter(|&bytes| bytes != 0)
        .ok_or(FatError::NoGeometry)?;
    for dir_index in 0..precomputed.tree.len() {
        let written = dir::emit(
            writer,
            precomputed.files,
            &precomputed.tree,
            &precomputed.cluster_map,
            &precomputed.aliases,
            precomputed.label,
            dir_index,
        )?;
        let clusters = u64::from(precomputed.cluster_map.dir_count(dir_index).unwrap_or(1));
        let capacity = clusters
            .checked_mul(cluster_bytes)
            .ok_or(FatError::ClusterOverflow)?;
        let pad = capacity
            .checked_sub(written)
            .ok_or(FatError::ClusterOverflow)?;
        if pad > 0 {
            sector::write_zeros(writer, pad)?;
        }
    }

    Ok(())
}

/// Streams exactly `size` bytes from `reader`, padded to the next cluster boundary.
#[cfg(feature = "alloc")]
pub(crate) fn stream_reader<W: Write, R: Read>(
    writer: &mut W,
    reader: &mut R,
    size: u64,
    cluster_bytes: u64,
) -> Result<()> {
    let mut buf = [0_u8; 8192];
    let buf_len = u64::try_from(buf.len()).unwrap_or(u64::MAX);
    let mut rem = size;
    while rem > 0 {
        let chunk = rem.min(buf_len);
        let wanted = usize::try_from(chunk).unwrap_or(buf.len());
        let read = reader
            .read(buf.get_mut(..wanted).unwrap_or(&mut []))
            .map_err(FatError::Io)?;
        if read == 0 {
            return Err(FatError::ShortRead {
                expected: size,
                remaining: rem,
            });
        }
        writer.write_all(buf.get(..read).unwrap_or(&[]))?;
        let consumed = u64::try_from(read).map_err(|_conversion_error| image_overflow())?;
        rem = rem.checked_sub(consumed).ok_or(FatError::ShortRead {
            expected: size,
            remaining: 0,
        })?;
    }
    if cluster_bytes == 0 {
        return Err(FatError::NoGeometry);
    }
    let rem_in_cluster = size
        .checked_rem(cluster_bytes)
        .ok_or(FatError::NoGeometry)?;
    if rem_in_cluster != 0 {
        let pad = cluster_bytes
            .checked_sub(rem_in_cluster)
            .ok_or(FatError::NoGeometry)?;
        sector::write_zeros(writer, pad)?;
    }

    Ok(())
}

/// Zero-fills the image up to `image_size`, aligning the first bulk write to a page.
#[cfg(feature = "alloc")]
pub(crate) fn pad_to_image<W: Write>(writer: &mut CountWriter<W>, image_size: u64) -> Result<()> {
    if writer.written >= image_size {
        return Ok(());
    }

    let remaining = image_size
        .checked_sub(writer.written)
        .ok_or_else(image_overflow)?;
    let aligned = writer
        .written
        .checked_next_multiple_of(DATA_ALIGN_BYTES)
        .ok_or_else(image_overflow)?;
    let pad = aligned
        .checked_sub(writer.written)
        .ok_or_else(image_overflow)?
        .min(remaining);
    sector::write_zeros(writer, pad)?;

    let remaining = image_size
        .checked_sub(writer.written)
        .ok_or_else(image_overflow)?;
    if remaining > 0 {
        sector::write_zeros(writer, remaining)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn count_writer_tracks_the_written_bytes() {
        // ARRANGE
        let mut sink = Vec::new();
        let mut writer = CountWriter {
            inner: &mut sink,
            written: 0,
        };

        // ACT
        writer.write_all(b"hello").expect("write must succeed");

        // ASSERT
        assert_eq!(writer.written, 5, "tracked bytes");
        assert_eq!(writer.inner.as_slice(), b"hello".as_slice(), "payload");
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn stream_reader_pads_to_the_cluster_boundary() {
        // ARRANGE
        let payload = b"0123456789";
        let mut reader = payload.as_slice();
        let mut out = Vec::new();

        // ACT
        stream_reader(&mut out, &mut reader, 10, 8).expect("stream must succeed");

        // ASSERT
        assert_eq!(out.len(), 16, "two clusters for ten bytes");
        assert_eq!(out.get(..10), Some(&payload[..]), "payload");
        assert_eq!(out.get(10..), Some(&[0_u8; 6][..]), "zero padding");
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn stream_reader_rejects_short_readers() {
        // ARRANGE
        let mut reader = b"short".as_slice();
        let mut out = Vec::new();

        // ACT
        let result = stream_reader(&mut out, &mut reader, 64, 8);

        // ASSERT
        assert!(
            matches!(
                result,
                Err(FatError::ShortRead {
                    expected: 64,
                    remaining: 59
                })
            ),
            "short readers must fail the build"
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn pad_to_image_fills_the_requested_size_with_zeros() {
        // ARRANGE
        let mut sink = Vec::new();
        let mut writer = CountWriter {
            inner: &mut sink,
            written: 0,
        };
        writer.write_all(b"prefix").expect("prefix must write");

        // ACT
        pad_to_image(&mut writer, 16 * 1024).expect("padding must succeed");

        // ASSERT
        assert_eq!(writer.written, 16 * 1024, "the image must reach its size");
        assert_eq!(
            writer.inner.len(),
            16 * 1024,
            "the sink must receive the padding"
        );
        assert_eq!(
            writer.inner.get(..6),
            Some(b"prefix".as_slice()),
            "the prefix must be preserved"
        );
        assert!(
            writer
                .inner
                .get(6..)
                .is_some_and(|tail| tail.iter().all(|&byte| byte == 0)),
            "the padding must be zero"
        );
    }
}
