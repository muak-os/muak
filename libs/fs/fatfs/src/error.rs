//! Error types for FAT filesystem operations.

use byte_access::error::ByteAccessError;
use thiserror::Error;

/// Error type for FAT filesystem operations.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Error, Debug)]
pub enum FatError {
    /// An I/O error occurred.
    #[error("I/O error: {0}")]
    Io(#[from] core::io::Error),

    /// A checked byte-slice write failed.
    #[error("byte write failed: {0}")]
    ByteAccess(#[from] ByteAccessError),

    /// The image exceeds the FAT32 size ceiling.
    #[error("image too large for FAT32: {size} bytes > {max}")]
    ImageTooLarge {
        /// Requested image size in bytes.
        size: u64,
        /// Largest supported FAT32 image size in bytes.
        max: u64,
    },

    /// The image is too small to hold a FAT32 volume.
    #[error("image too small for a FAT32 volume")]
    ImageTooSmall,

    /// No FAT type fits the requested image size.
    #[error("image size insufficient for any FAT type")]
    NoGeometry,

    /// The payload needs a volume larger than the FAT32 ceiling.
    #[error("volume would exceed the FAT32 ceiling")]
    VolumeTooLarge,

    /// The file exceeds the largest size a FAT32 directory entry can express.
    #[error("file too large for FAT32 directory entry: {size} bytes > {max}")]
    FileTooLarge {
        /// File size in bytes.
        size: u64,
        /// Largest size a FAT32 directory entry can express.
        max: u64,
    },

    /// The layout does not provide enough data clusters.
    #[error("need {needed} data clusters but only {available} available")]
    NeedClusters {
        /// Data clusters required by the payload.
        needed: u64,
        /// Data clusters provided by the layout.
        available: u64,
    },

    /// A cluster index exceeds the FAT32 range.
    #[error("cluster index exceeds FAT32 range")]
    ClusterIndexOutOfRange,

    /// A directory needs more clusters than its 32-bit count field can hold.
    #[error("directory cluster count does not fit in 32 bits")]
    ClusterCountOverflow,

    /// Advancing the cluster cursor overflowed.
    #[error("cluster overflow")]
    ClusterOverflow,

    /// No free 8.3 alias remains for a directory entry.
    #[error("no free 8.3 alias left")]
    NoAlias,

    /// The caller-provided scratch storage is too small.
    #[error("scratch too small: {provided} words available, {needed} needed")]
    ScratchTooSmall {
        /// Words required by the index layout.
        needed: usize,
        /// Words the caller provided.
        provided: usize,
    },

    /// The reader ended before the declared file size.
    #[error("reader EOF before declared size: {expected} bytes expected, {remaining} remaining")]
    ShortRead {
        /// Declared file size in bytes.
        expected: u64,
        /// Bytes still expected when the reader ended.
        remaining: u64,
    },
}

/// Result type alias for FAT filesystem operations.
pub type Result<T> = core::result::Result<T, FatError>;

const fn assert_send_sync_static<T: Send + Sync + 'static>() {}
const _: () = assert_send_sync_static::<FatError>();

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::string::ToString as _;
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn display_text_is_pinned_for_every_variant() {
        // ARRANGE
        let cases: &[(FatError, &str)] = &[
            (
                FatError::Io(core::io::Error::from(core::io::ErrorKind::UnexpectedEof)),
                "I/O error: unexpected end of file",
            ),
            (
                FatError::ByteAccess(ByteAccessError::TooSmall {
                    capacity: 8,
                    required: 10,
                }),
                "byte write failed: buffer too small: need 10 bytes, capacity 8",
            ),
            (
                FatError::ImageTooLarge { size: 10, max: 8 },
                "image too large for FAT32: 10 bytes > 8",
            ),
            (
                FatError::ImageTooSmall,
                "image too small for a FAT32 volume",
            ),
            (
                FatError::NoGeometry,
                "image size insufficient for any FAT type",
            ),
            (
                FatError::VolumeTooLarge,
                "volume would exceed the FAT32 ceiling",
            ),
            (
                FatError::FileTooLarge { size: 10, max: 8 },
                "file too large for FAT32 directory entry: 10 bytes > 8",
            ),
            (
                FatError::NeedClusters {
                    needed: 10,
                    available: 8,
                },
                "need 10 data clusters but only 8 available",
            ),
            (
                FatError::ClusterIndexOutOfRange,
                "cluster index exceeds FAT32 range",
            ),
            (
                FatError::ClusterCountOverflow,
                "directory cluster count does not fit in 32 bits",
            ),
            (FatError::ClusterOverflow, "cluster overflow"),
            (FatError::NoAlias, "no free 8.3 alias left"),
            (
                FatError::ScratchTooSmall {
                    needed: 10,
                    provided: 8,
                },
                "scratch too small: 8 words available, 10 needed",
            ),
            (
                FatError::ShortRead {
                    expected: 10,
                    remaining: 4,
                },
                "reader EOF before declared size: 10 bytes expected, 4 remaining",
            ),
        ];

        // ACT
        let rendered: Vec<_> = cases.iter().map(|case| case.0.to_string()).collect();

        // ASSERT
        for (case, actual) in cases.iter().zip(&rendered) {
            assert_eq!(actual.as_str(), case.1);
        }
    }
}
