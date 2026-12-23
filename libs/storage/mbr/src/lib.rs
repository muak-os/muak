//! No std, safe, sans-io, allocation-free MBR primary partition entry codec and sector builders.

#![no_std]
#![cfg_attr(feature = "alloc", feature(alloc_io))]
#![feature(core_io)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "alloc")]
extern crate alloc;

pub mod error;
pub mod units;

#[cfg(feature = "alloc")]
use alloc::io::Read;
use core::io::Write;
use core::ops::Range;

#[cfg(feature = "alloc")]
use crate::error::MbrError;
use crate::error::Result;
use crate::units::{Lba, SectorCount};

/// The byte offset of the first MBR partition entry.
pub const PARTITION_ENTRY_OFFSET: usize = 446;

/// The canonical MBR boot signature.
pub const BOOT_SIGNATURE: [u8; 2] = [0x55, 0xAA];

/// The EFI System Partition MBR type.
pub const EFI_SYSTEM_TYPE: u8 = 0xEF;

/// Size of a complete MBR sector in bytes.
pub const BYTES: usize = 512;

/// Size of a single MBR partition entry in bytes.
pub const ENTRY_SIZE: usize = 16;

/// Number of MBR partition entry slots.
pub const ENTRIES: usize = 4;

/// A single MBR partition entry in LBA form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartitionEntry {
    /// Whether the partition is bootable.
    pub bootable: bool,
    /// MBR partition type byte.
    pub partition_type: u8,
    /// Starting LBA of the partition.
    pub starting_lba: Lba,
    /// Size of the partition in LBAs.
    pub size_lba: SectorCount,
}

impl PartitionEntry {
    /// Serializes this entry into a 16-byte MBR partition entry.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::MbrError::FieldOutOfRange`] when an LBA or sector
    /// count does not fit its 32-bit on-disk field.
    #[must_use = "callers need the bytes to write the entry"]
    pub fn to_bytes(self) -> Result<[u8; ENTRY_SIZE]> {
        let mut entry = [0_u8; ENTRY_SIZE];
        let starting_lba = self.starting_lba.to_u32()?;
        let size_lba = self.size_lba.to_u32()?;
        put(&mut entry, 0..1, &[u8::from(self.bootable)]);
        put(&mut entry, 1..4, &[0x00, 0x02, 0x00]);
        put(&mut entry, 4..5, &[self.partition_type]);
        put(&mut entry, 5..8, &[0xFF, 0xFF, 0xFF]);
        put(&mut entry, 8..12, &starting_lba.to_le_bytes());
        put(&mut entry, 12..16, &size_lba.to_le_bytes());

        Ok(entry)
    }

    /// Parses a 16-byte entry, returning `None` for unused (empty) slots.
    #[cfg(feature = "alloc")]
    pub(crate) fn decode(bytes: &[u8; ENTRY_SIZE]) -> Option<Self> {
        let partition_type = *bytes.get(4)?;
        if partition_type == 0 {
            return None;
        }

        Some(Self {
            bootable: *bytes.first()? != 0,
            partition_type,
            starting_lba: le_u32(bytes, 8..12)?.into(),
            size_lba: le_u32(bytes, 12..16)?.into(),
        })
    }
}

/// Returns a complete 512-byte MBR sector embedding `entry` at the partition slot and the boot signature at the end.
///
/// # Errors
///
/// Returns [`crate::error::MbrError::FieldOutOfRange`] when an LBA or sector
/// count does not fit its 32-bit on-disk field.
#[must_use = "callers need the sector bytes to write the MBR"]
pub fn bytes(entry: &PartitionEntry) -> Result<[u8; BYTES]> {
    let mut mbr = [0_u8; BYTES];
    put(
        &mut mbr,
        PARTITION_ENTRY_OFFSET..PARTITION_ENTRY_OFFSET + ENTRY_SIZE,
        &entry.to_bytes()?,
    );
    put(&mut mbr, BYTES - 2..BYTES, &BOOT_SIGNATURE);

    Ok(mbr)
}

/// Writes a complete MBR sector with the given partition entries sequentially.
///
/// # Errors
///
/// Returns [`crate::error::MbrError::FieldOutOfRange`] when an LBA or sector
/// count does not fit its 32-bit on-disk field, or when writing the data fails.
pub fn write<W: Write>(writer: &mut W, entries: &[Option<PartitionEntry>; ENTRIES]) -> Result<()> {
    let mut sector = [0_u8; BYTES];
    for (index, entry) in entries.iter().copied().enumerate() {
        let Some(entry) = entry else {
            continue;
        };
        let Some(range) = entry_range(index) else {
            continue;
        };
        put(&mut sector, range, &entry.to_bytes()?);
    }
    put(&mut sector, BYTES - 2..BYTES, &BOOT_SIGNATURE);
    writer.write_all(&sector)?;

    Ok(())
}

fn entry_range(index: usize) -> Option<Range<usize>> {
    let start = index
        .checked_mul(ENTRY_SIZE)
        .and_then(|offset| PARTITION_ENTRY_OFFSET.checked_add(offset))?;
    let end = start.checked_add(ENTRY_SIZE)?;

    Some(start..end)
}

/// Reads and parses the four partition entries of an MBR sector.
///
/// # Errors
///
/// Returns an error when the sector cannot be read or the boot signature is missing.
#[cfg(feature = "alloc")]
pub fn read<R: Read>(reader: &mut R) -> Result<[Option<PartitionEntry>; ENTRIES]> {
    let mut sector = [0_u8; BYTES];
    reader.read_exact(&mut sector)?;
    let signature = sector.get(BYTES - 2..BYTES);
    if signature != Some(BOOT_SIGNATURE.as_slice()) {
        return Err(MbrError::BootSignature);
    }

    let (_boot, tail) = sector.split_at(PARTITION_ENTRY_OFFSET);
    let (entries_region, _signature_region) = tail.split_at(ENTRIES * ENTRY_SIZE);

    let mut entries = [None; ENTRIES];
    for (slot, chunk) in entries
        .iter_mut()
        .zip(entries_region.as_chunks::<ENTRY_SIZE>().0)
    {
        *slot = PartitionEntry::decode(chunk);
    }

    Ok(entries)
}

fn put(bytes: &mut [u8], range: Range<usize>, data: &[u8]) {
    if let Some(dst) = bytes.get_mut(range) {
        dst.copy_from_slice(data);
    }
}

#[cfg(feature = "alloc")]
fn le_u32(bytes: &[u8; ENTRY_SIZE], range: Range<usize>) -> Option<u32> {
    let value: [u8; 4] = bytes.get(range)?.try_into().ok()?;

    Some(u32::from_le_bytes(value))
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::format;
    use alloc::vec::Vec;

    use super::*;
    use crate::error::MbrError;

    fn efi_entry() -> PartitionEntry {
        PartitionEntry {
            bootable: true,
            partition_type: EFI_SYSTEM_TYPE,
            starting_lba: Lba::new(2048),
            size_lba: SectorCount::new(4096),
        }
    }

    fn linux_entry() -> PartitionEntry {
        PartitionEntry {
            bootable: false,
            partition_type: 0x83,
            starting_lba: Lba::new(1),
            size_lba: SectorCount::new(1),
        }
    }

    #[test]
    fn to_bytes_embeds_entry_fields() {
        // ARRANGE
        let entry = PartitionEntry {
            bootable: false,
            partition_type: 0x83,
            starting_lba: Lba::new(1),
            size_lba: SectorCount::new(7),
        };

        // ACT
        let bytes = entry.to_bytes().expect("entry must encode");

        // ASSERT
        assert_eq!(bytes.first(), Some(&0));
        assert_eq!(bytes.get(4), Some(&0x83));
        assert_eq!(bytes.get(8..12), Some(&1_u32.to_le_bytes()[..]));
        assert_eq!(bytes.get(12..16), Some(&7_u32.to_le_bytes()[..]));
    }

    #[test]
    fn to_bytes_embeds_bootable_entry_fields() {
        // ARRANGE
        let entry = efi_entry();

        // ACT
        let encoded = entry.to_bytes().expect("entry must encode");

        // ASSERT
        assert_eq!(encoded.len(), ENTRY_SIZE);
        assert_eq!(encoded.first(), Some(&u8::from(entry.bootable)));
        assert_eq!(encoded.get(4), Some(&EFI_SYSTEM_TYPE));
        assert_eq!(
            encoded.get(8..12),
            Some(
                entry
                    .starting_lba
                    .to_u32()
                    .expect("fits")
                    .to_le_bytes()
                    .as_slice()
            )
        );
        assert_eq!(
            encoded.get(12..16),
            Some(
                entry
                    .size_lba
                    .to_u32()
                    .expect("fits")
                    .to_le_bytes()
                    .as_slice()
            )
        );
    }

    #[test]
    fn to_bytes_rejects_values_beyond_32_bits() {
        // ARRANGE
        let too_big = u64::from(u32::MAX) + 1;
        let entry = PartitionEntry {
            bootable: false,
            partition_type: 0x83,
            starting_lba: Lba::new(too_big),
            size_lba: SectorCount::new(1),
        };

        // ACT
        let result = entry.to_bytes();

        // ASSERT
        assert!(matches!(result, Err(MbrError::FieldOutOfRange(value)) if value == too_big));
    }

    #[test]
    fn bytes_rejects_an_overflowing_entry() {
        // ARRANGE
        let too_big = u64::from(u32::MAX) + 1;
        let entry = PartitionEntry {
            bootable: false,
            partition_type: 0x83,
            starting_lba: Lba::new(1),
            size_lba: SectorCount::new(too_big),
        };

        // ACT
        let result = bytes(&entry);

        // ASSERT
        assert!(matches!(result, Err(MbrError::FieldOutOfRange(value)) if value == too_big));
    }

    #[test]
    fn write_rejects_an_overflowing_entry_before_emitting_bytes() {
        // ARRANGE
        let too_big = u64::from(u32::MAX) + 1;
        let entries = [
            Some(PartitionEntry {
                bootable: false,
                partition_type: 0x83,
                starting_lba: Lba::new(too_big),
                size_lba: SectorCount::new(1),
            }),
            None,
            None,
            None,
        ];
        let mut sector = Vec::new();

        // ACT
        let result = write(&mut sector, &entries);

        // ASSERT
        assert!(matches!(result, Err(MbrError::FieldOutOfRange(value)) if value == too_big));
        assert!(
            sector.is_empty(),
            "an invalid entry must not write a sector"
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn to_bytes_then_decode_round_trips() {
        // ARRANGE
        let entry = PartitionEntry {
            bootable: true,
            partition_type: 0xEF,
            starting_lba: Lba::new(2048),
            size_lba: SectorCount::new(4096),
        };

        // ACT
        let decoded = PartitionEntry::decode(&entry.to_bytes().expect("entry must encode"))
            .expect("entry must decode");

        // ASSERT
        assert_eq!(decoded, entry);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn decode_returns_none_for_zeroed_entry() {
        // ARRANGE
        let entry_bytes = [0_u8; ENTRY_SIZE];

        // ACT
        let decoded = PartitionEntry::decode(&entry_bytes);

        // ASSERT
        assert!(decoded.is_none());
    }

    #[test]
    fn entry_debug_output_is_readable() {
        // ARRANGE
        let entry = linux_entry();

        // ACT
        let debug = format!("{entry:?}");

        // ASSERT
        assert!(debug.contains("PartitionEntry"));
    }

    #[test]
    fn bytes_embeds_entry_and_signature() {
        // ARRANGE
        let entry = linux_entry();

        // ACT
        let mbr = bytes(&entry).expect("entry must encode");

        // ASSERT
        assert_eq!(mbr.len(), BYTES);
        assert_eq!(mbr.get(PARTITION_ENTRY_OFFSET + 4), Some(&0x83));
        assert_eq!(mbr.get(BYTES - 2), Some(&0x55));
        assert_eq!(mbr.get(BYTES - 1), Some(&0xAA));
    }

    #[test]
    fn write_emits_a_full_sector_with_signature_and_entry_type() {
        // ARRANGE
        let entry = efi_entry();
        let mut entries = [None; ENTRIES];
        if let Some(slot) = entries.first_mut() {
            *slot = Some(entry);
        }
        let mut sector = Vec::new();

        // ACT
        write(&mut sector, &entries).expect("write must succeed");

        // ASSERT
        assert_eq!(sector.len(), BYTES);
        assert_eq!(
            sector.get(BYTES - 2..BYTES),
            Some(BOOT_SIGNATURE.as_slice())
        );
        assert_eq!(
            sector.get(PARTITION_ENTRY_OFFSET + 4),
            Some(&EFI_SYSTEM_TYPE)
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn write_then_read_round_trips() {
        // ARRANGE
        let entries = [Some(linux_entry()), None, None, None];

        // ACT
        let mut buf = Vec::new();
        write(&mut buf, &entries).expect("write must succeed");
        let decoded = read(&mut buf.as_slice()).expect("read must succeed");

        // ASSERT
        assert_eq!(decoded, entries);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_rejects_missing_signature() {
        // ARRANGE
        let mut sector = [0_u8; BYTES];
        if let Some(byte) = sector.get_mut(PARTITION_ENTRY_OFFSET + 4) {
            *byte = 0x83;
        }

        // ACT
        let result = read(&mut sector.as_slice());

        // ASSERT
        assert!(matches!(result, Err(MbrError::BootSignature)));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn read_returns_none_for_empty_slots() {
        // ARRANGE
        let mut sector = [0_u8; BYTES];
        if let Some(byte) = sector.get_mut(PARTITION_ENTRY_OFFSET + 4) {
            *byte = 0x83;
        }
        if let Some(sig) = sector.get_mut(BYTES - 2..) {
            sig.copy_from_slice(&BOOT_SIGNATURE);
        }

        // ACT
        let entries = read(&mut sector.as_slice()).expect("read must succeed");

        // ASSERT
        assert!(entries[0].is_some());
        assert!(entries[1].is_none());
        assert!(entries[2].is_none());
        assert!(entries[3].is_none());
    }
}
