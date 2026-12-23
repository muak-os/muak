//! Error type and shared result alias.

use byte_access::error::ByteAccessError;
use thiserror::Error;

/// Errors returned by GPT operations.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the GPT format name"
)]
#[derive(Debug, Error)]
pub enum GptError {
    /// The header sector does not start with the GPT signature.
    #[error("invalid GPT signature")]
    InvalidSignature,
    /// The header revision is older than the supported 1.0.
    #[error("unsupported GPT revision {0}")]
    UnsupportedRevision(u32),
    /// The header claims a size smaller than the 92 protected bytes.
    #[error("GPT header too small ({0} bytes)")]
    HeaderTooSmall(u32),
    /// The header CRC does not match the computed value.
    #[error("GPT header CRC mismatch: expected {expected:#010x}, got {actual:#010x}")]
    HeaderCrc {
        /// CRC computed from the header bytes.
        expected: u32,
        /// CRC stored in the header.
        actual: u32,
    },
    /// A header field is missing from the 512-byte sector.
    #[error("GPT header truncated")]
    HeaderTruncated,
    /// The partition entries LBA cannot be converted to a byte offset.
    #[error("partition entries LBA overflowed")]
    EntriesLbaOverflow,
    /// The header declares an unsupported number of partition entries.
    #[error("unsupported partition entries count ({0})")]
    UnsupportedEntryCount(u32),
    /// The header declares an unsupported partition entry size.
    #[error("unsupported partition entry size ({0})")]
    UnsupportedEntrySize(u32),
    /// The primary partition entries are not located at LBA 2.
    #[error("primary GPT entries must start at LBA 2 (got {0})")]
    PrimaryEntriesNotAtLba2(u64),
    /// The backup partition entries are not located where the disk geometry puts them.
    #[error("backup GPT entries must start at LBA {expected} (got {actual})")]
    BackupEntriesLba {
        /// LBA the disk geometry reserves for the backup entries array.
        expected: u64,
        /// Entries LBA stored in the backup header.
        actual: u64,
    },
    /// The header's first usable LBA is greater than its last usable LBA.
    #[error("GPT usable LBA range is inverted (first {first}, last {last})")]
    UsableRangeInverted {
        /// First usable LBA from the header.
        first: u64,
        /// Last usable LBA from the header.
        last: u64,
    },
    /// The first usable LBA overlaps the primary partition entries array.
    #[error("first usable LBA overlaps the partition entries (first {first}, minimum {minimum})")]
    FirstUsableOverlapsEntries {
        /// First usable LBA from the header.
        first: u64,
        /// Minimum LBA that clears the entries array.
        minimum: u64,
    },
    /// The partition entries CRC does not match the computed value.
    #[error("GPT entries CRC mismatch: expected {expected:#010x}, got {actual:#010x}")]
    EntriesCrc {
        /// CRC computed from the entries bytes.
        expected: u32,
        /// CRC stored in the header.
        actual: u32,
    },
    /// The stream ended before the partition entries could be read.
    #[error("stream ended before GPT entries")]
    StreamEnded,
    /// The disk size in bytes overflows when derived from the sector count.
    #[error("disk size overflowed")]
    DiskSizeOverflow,
    /// The sector size is smaller than the 512-byte protective MBR and GPT header.
    #[error("sector size {0} is smaller than the 512-byte protective MBR and GPT header")]
    SectorSizeTooSmall(u64),
    /// The disk is too small to hold a GPT plus its backup.
    #[error("disk too small for GPT ({sectors} sectors)")]
    DiskTooSmall {
        /// Number of sectors on the disk.
        sectors: u64,
    },
    /// The table's last usable LBA does not fit on the disk.
    #[error("last usable LBA exceeds disk size (last {last}, maximum {maximum})")]
    LastUsableExceedsDisk {
        /// Last usable LBA of the table.
        last: u64,
        /// Highest last usable LBA the disk allows.
        maximum: u64,
    },
    /// A partition number cannot be converted to a slot index.
    #[error("invalid partition number {0}")]
    InvalidPartitionNumber(u32),
    /// A partition number falls outside the entry array.
    #[error("partition number {0} out of range")]
    PartitionNumberOutOfRange(u32),
    /// The addressed partition slot is empty.
    #[error("partition {0} is already not set")]
    PartitionSlotEmpty(u32),
    /// The encoded partition name exceeds the on-disk capacity.
    #[error("GPT partition name is {units} UTF-16 units, the maximum is 36")]
    NameTooLong {
        /// Number of UTF-16 units in the rejected name.
        units: usize,
    },
    /// The partition name contains a NUL that would truncate it on disk.
    #[error("GPT partition name contains a NUL character")]
    NameContainsNul,
    /// Wraps invalid partition placement requests.
    #[error("invalid partition placement: {0}")]
    Placement(#[from] PlacementError),
    /// Wraps MBR encoding failures.
    #[error("MBR error: {0}")]
    Mbr(#[from] mbr::error::MbrError),
    /// Wraps underlying I/O failures.
    #[error("I/O error: {0}")]
    Io(#[from] core::io::Error),
}

/// Errors returned when placing a partition into a GPT.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally ends with the error module name"
)]
#[derive(Debug, Clone, Copy, Error, PartialEq, Eq)]
pub enum PlacementError {
    /// No free partition slot remains.
    #[error("no free GPT partition slots")]
    NoFreeSlot,
    /// The requested exact slot already holds a partition.
    #[error("partition slot {0} is already in use")]
    SlotInUse(u32),
    /// The partition referenced as a start anchor does not exist.
    #[error("cannot place after missing partition {0}")]
    MissingPartition(u32),
    /// The LBA after the last used partition overflows.
    #[error("partition start LBA overflowed after last used partition")]
    StartOverflowAfterLastUsed,
    /// The LBA after a referenced partition overflows.
    #[error("partition start LBA overflowed after partition {0}")]
    StartOverflowAfterPartition(u32),
    /// The partition start LBA alignment overflows.
    #[error("partition start LBA alignment overflowed")]
    AlignedStartOverflow,
    /// The partition end LBA overflows.
    #[error("partition end LBA overflowed")]
    EndOverflow,
    /// The resolved partition size is zero.
    #[error("partition size must be greater than zero")]
    ZeroSize,
    /// The partition start LBA is after its end LBA.
    #[error("partition {number} start LBA {start} is after end LBA {end}")]
    StartAfterEnd {
        /// Partition number being placed.
        number: u32,
        /// Resolved start LBA.
        start: u64,
        /// Resolved end LBA.
        end: u64,
    },
    /// The partition starts before the first usable LBA.
    #[error("partition {number} starts before first usable LBA {first}")]
    BeforeFirstUsable {
        /// Partition number being placed.
        number: u32,
        /// Resolved start LBA.
        start: u64,
        /// First usable LBA of the table.
        first: u64,
    },
    /// The partition ends after the last usable LBA.
    #[error("partition {number} ends after last usable LBA {last}")]
    AfterLastUsable {
        /// Partition number being placed.
        number: u32,
        /// Resolved end LBA.
        end: u64,
        /// Last usable LBA of the table.
        last: u64,
    },
    /// The partition overlaps an already placed partition.
    #[error("partition {number} overlaps partition {existing}")]
    Overlap {
        /// Partition number being placed.
        number: u32,
        /// Existing partition it overlaps.
        existing: u32,
    },
    /// The disk sector count overflows while growing to fit the partition.
    #[error("disk sector count overflowed while growing")]
    DiskGrowthOverflow,
}

impl From<ByteAccessError> for GptError {
    fn from(_error: ByteAccessError) -> Self {
        Self::HeaderTruncated
    }
}

/// Shared result type for GPT operations.
pub type Result<T> = core::result::Result<T, GptError>;

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::format;
    use alloc::string::ToString as _;
    use core::error::Error as _;

    use super::*;

    #[test]
    fn header_crc_displays_expected_and_actual() {
        // ARRANGE
        let error = GptError::HeaderCrc {
            expected: 1,
            actual: 2,
        };

        // ACT
        let rendered = error.to_string();

        // ASSERT
        assert_eq!(
            rendered,
            format!(
                "GPT header CRC mismatch: expected {:#010x}, got {:#010x}",
                1_u32, 2_u32
            )
        );
    }

    #[test]
    fn sector_size_too_small_displays_the_minimum_structure_size() {
        // ARRANGE
        let error = GptError::SectorSizeTooSmall(256);

        // ACT
        let rendered = error.to_string();

        // ASSERT
        assert_eq!(
            rendered,
            "sector size 256 is smaller than the 512-byte protective MBR and GPT header"
        );
    }

    #[test]
    fn placement_overlap_displays_both_partition_numbers() {
        // ARRANGE
        let error = PlacementError::Overlap {
            number: 2,
            existing: 1,
        };

        // ACT
        let rendered = error.to_string();

        // ASSERT
        assert_eq!(rendered, "partition 2 overlaps partition 1");
    }

    #[test]
    fn truncated_maps_byte_access_errors_to_header_truncated() {
        // ARRANGE
        let errors = [
            ByteAccessError::Truncated {
                available: 0,
                required: 8,
            },
            ByteAccessError::TooSmall {
                capacity: 0,
                required: 8,
            },
            ByteAccessError::Overflow,
        ];

        // ACT
        let mapped = errors.map(GptError::from);

        // ASSERT
        for error in mapped {
            assert!(matches!(error, GptError::HeaderTruncated));
        }
    }

    #[test]
    fn io_error_reports_its_source() {
        // ARRANGE
        let source = core::io::Error::from(core::io::ErrorKind::Other);

        // ACT
        let error = GptError::from(source);

        // ASSERT
        assert!(error.source().is_some());
        assert!(error.to_string().starts_with("I/O error:"));
    }
}
