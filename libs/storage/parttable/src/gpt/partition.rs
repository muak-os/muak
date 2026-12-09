//! GPT partition entry wire format and partition type GUIDs.

use super::name::{NAME_UNITS, Name};

/// Linux filesystem partition type GUID (0FC63DAF-8483-4772-8E79-3D69D8477DE4).
pub const LINUX_FS_GUID: [u8; 16] = [
    0xaf, 0x3d, 0xc6, 0x0f, 0x83, 0x84, 0x72, 0x47, 0x8e, 0x79, 0x3d, 0x69, 0xd8, 0x47, 0x7d, 0xe4,
];

// Partition entry field offsets within the 128-byte entry.
const ENT_TYPE_GUID: core::ops::Range<usize> = 0..16;
const ENT_UNIQUE_GUID: core::ops::Range<usize> = 16..32;
const ENT_STARTING_LBA: core::ops::Range<usize> = 32..40;
const ENT_ENDING_LBA: core::ops::Range<usize> = 40..48;
const ENT_ATTRIBUTES: core::ops::Range<usize> = 48..56;
const ENT_NAME_START: usize = 56;
const ENT_NAME_MAX_BYTES: usize = 72;

/// A GPT partition entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Partition {
    /// GPT partition type GUID.
    pub type_guid: [u8; 16],
    /// Unique partition GUID.
    pub unique_guid: [u8; 16],
    /// First LBA of the partition.
    pub starting_lba: u64,
    /// Last LBA of the partition (inclusive).
    pub ending_lba: u64,
    /// Partition attributes bitfield.
    pub attributes: u64,
    /// Partition name.
    pub name: Name,
}

impl Partition {
    /// Serializes this entry into 128 bytes.
    #[must_use = "callers need the bytes to write the entry"]
    pub(crate) fn encode(&self) -> [u8; 128] {
        let mut bytes = [0_u8; 128];
        put(&mut bytes, ENT_TYPE_GUID, &self.type_guid);
        put(&mut bytes, ENT_UNIQUE_GUID, &self.unique_guid);
        put(
            &mut bytes,
            ENT_STARTING_LBA,
            &self.starting_lba.to_le_bytes(),
        );
        put(&mut bytes, ENT_ENDING_LBA, &self.ending_lba.to_le_bytes());
        put(&mut bytes, ENT_ATTRIBUTES, &self.attributes.to_le_bytes());

        let mut name_bytes = [0_u8; ENT_NAME_MAX_BYTES];
        for (dst, unit) in name_bytes
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(self.name.as_units())
        {
            dst.copy_from_slice(&unit.to_le_bytes());
        }
        put(
            &mut bytes,
            ENT_NAME_START..ENT_NAME_START.saturating_add(ENT_NAME_MAX_BYTES),
            &name_bytes,
        );

        bytes
    }

    /// Parses a 128-byte entry, returning `None` for unused (zeroed) slots.
    pub(crate) fn decode(bytes: &[u8; 128]) -> Option<Self> {
        let mut type_guid = [0_u8; 16];
        type_guid.copy_from_slice(slice(bytes, ENT_TYPE_GUID)?);
        if type_guid == [0; 16] {
            return None;
        }
        let mut unique_guid = [0_u8; 16];
        unique_guid.copy_from_slice(slice(bytes, ENT_UNIQUE_GUID)?);
        let name = decode_name(bytes)?;

        Some(Self {
            type_guid,
            unique_guid,
            starting_lba: le_u64(bytes, ENT_STARTING_LBA)?,
            ending_lba: le_u64(bytes, ENT_ENDING_LBA)?,
            attributes: le_u64(bytes, ENT_ATTRIBUTES)?,
            name,
        })
    }
}

fn decode_name(bytes: &[u8; 128]) -> Option<Name> {
    let raw = bytes.get(ENT_NAME_START..ENT_NAME_START.saturating_add(ENT_NAME_MAX_BYTES))?;
    let mut units = [0_u16; NAME_UNITS];
    for (slot, chunk) in units.iter_mut().zip(raw.as_chunks::<2>().0) {
        *slot = u16::from_le_bytes(*chunk);
    }

    Some(Name::from_units(&units))
}

fn slice(bytes: &[u8; 128], range: core::ops::Range<usize>) -> Option<&[u8]> {
    bytes.get(range)
}

fn le_u64(bytes: &[u8; 128], range: core::ops::Range<usize>) -> Option<u64> {
    let value: [u8; 8] = slice(bytes, range)?.try_into().ok()?;

    Some(u64::from_le_bytes(value))
}

fn put(bytes: &mut [u8; 128], range: core::ops::Range<usize>, data: &[u8]) {
    if let Some(dst) = bytes.get_mut(range) {
        dst.copy_from_slice(data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(source: &str) -> Name {
        Name::new(source).expect("valid name")
    }

    #[test]
    fn encode_then_decode_round_trips() {
        // ARRANGE
        let partition = Partition {
            type_guid: esp::EFI_GUID,
            unique_guid: [0xAB; 16],
            starting_lba: 2048,
            ending_lba: 4095,
            attributes: 0x42,
            name: name("EFI"),
        };

        // ACT
        let bytes = partition.encode();
        let decoded = Partition::decode(&bytes).expect("entry must decode");

        // ASSERT
        assert_eq!(decoded, partition);
    }

    #[test]
    fn decode_returns_none_for_zeroed_entry() {
        // ARRANGE
        let bytes = [0_u8; 128];

        // ACT
        let decoded = Partition::decode(&bytes);

        // ASSERT
        assert!(decoded.is_none());
    }

    #[test]
    fn encode_writes_full_names_into_the_72_byte_field() {
        // ARRANGE
        let long = "A".repeat(NAME_UNITS);
        let partition = Partition {
            type_guid: esp::EFI_GUID,
            unique_guid: [0xAB; 16],
            starting_lba: 2048,
            ending_lba: 4095,
            attributes: 0,
            name: name(&long),
        };

        // ACT
        let bytes = partition.encode();
        let decoded = Partition::decode(&bytes).expect("entry must decode");

        // ASSERT
        assert_eq!(decoded.name.chars().count(), NAME_UNITS);
        assert_eq!(decoded.name, long.as_str());
    }

    #[test]
    fn decode_trims_nul_padding_from_name() {
        // ARRANGE
        let partition = Partition {
            type_guid: LINUX_FS_GUID,
            unique_guid: [0xBC; 16],
            starting_lba: 4096,
            ending_lba: 8191,
            attributes: 0,
            name: name("BULK"),
        };
        let bytes = partition.encode();

        // ACT
        let decoded = Partition::decode(&bytes).expect("entry must decode");

        // ASSERT
        assert_eq!(decoded.name, "BULK");
        assert_eq!(decoded.type_guid, LINUX_FS_GUID);
    }

    #[test]
    fn le_u64_rejects_truncated_field() {
        // ARRANGE
        let bytes = [0_u8; 128];

        // ACT
        let result = le_u64(&bytes, 0..4);

        // ASSERT
        assert!(result.is_none());
    }

    #[test]
    fn le_u64_rejects_out_of_range() {
        // ARRANGE
        let bytes = [0_u8; 128];

        // ACT
        let result = le_u64(&bytes, 128..136);

        // ASSERT
        assert!(result.is_none());
    }

    #[test]
    fn slice_rejects_out_of_range() {
        // ARRANGE
        let bytes = [0_u8; 128];

        // ACT
        let result = slice(&bytes, 128..136);

        // ASSERT
        assert!(result.is_none());
    }
}
