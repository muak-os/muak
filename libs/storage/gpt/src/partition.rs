//! GPT partition entry wire format and partition type GUIDs.

use core::ops::Range;

use super::name::{Name, UNITS};
use super::table::{ENTRIES_COUNT, ENTRY_SIZE};

/// Linux filesystem partition type GUID (0FC63DAF-8483-4772-8E79-3D69D8477DE4).
pub const LINUX_FS_GUID: [u8; 16] = [
    0xaf, 0x3d, 0xc6, 0x0f, 0x83, 0x84, 0x72, 0x47, 0x8e, 0x79, 0x3d, 0x69, 0xd8, 0x47, 0x7d, 0xe4,
];

// Size in bytes of a single GPT partition entry. Must match `table::ENTRY_SIZE`.
const ENTRY_BYTES: usize = 128;

// Partition entry field offsets within the 128-byte entry.
const ENT_TYPE_GUID: Range<usize> = 0..16;
const ENT_UNIQUE_GUID: Range<usize> = 16..32;
const ENT_STARTING_LBA: Range<usize> = 32..40;
const ENT_ENDING_LBA: Range<usize> = 40..48;
const ENT_ATTRIBUTES: Range<usize> = 48..56;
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
    /// Serializes this entry into the first 128 bytes of `slot`.
    pub(crate) fn encode_into(&self, slot: &mut [u8]) {
        let Some(slot) = slot.get_mut(..ENTRY_BYTES) else {
            return;
        };
        slot.fill(0);
        put(slot, ENT_TYPE_GUID, &self.type_guid);
        put(slot, ENT_UNIQUE_GUID, &self.unique_guid);
        put(slot, ENT_STARTING_LBA, &self.starting_lba.to_le_bytes());
        put(slot, ENT_ENDING_LBA, &self.ending_lba.to_le_bytes());
        put(slot, ENT_ATTRIBUTES, &self.attributes.to_le_bytes());

        for (index, unit) in self.name.as_units().iter().enumerate() {
            put_name_unit(slot, index, *unit);
        }
    }

    /// Decodes slot `number`, returning `None` for unused (zeroed) slots.
    pub(crate) fn decode(number: u32, entries: &[u8]) -> Option<Self> {
        decode_slot(entries.get(slot_range(number)?)?)
    }
}

/// Returns the byte range of slot `number` inside the partition entries array.
pub(crate) fn slot_range(number: u32) -> Option<Range<usize>> {
    let index = usize::try_from(number).ok()?.checked_sub(1)?;
    if index >= ENTRIES_COUNT {
        return None;
    }
    let size = usize::try_from(ENTRY_SIZE).ok()?;
    let start = index.checked_mul(size)?;

    Some(start..start.checked_add(size)?)
}

fn put_name_unit(slot: &mut [u8], index: usize, unit: u16) {
    let Some(start) = index
        .checked_mul(2)
        .and_then(|offset| ENT_NAME_START.checked_add(offset))
    else {
        return;
    };
    let Some(end) = start.checked_add(2) else {
        return;
    };
    put(slot, start..end, &unit.to_le_bytes());
}

fn decode_slot(slot: &[u8]) -> Option<Partition> {
    let type_guid: [u8; 16] = slice(slot, ENT_TYPE_GUID)?.try_into().ok()?;
    if type_guid == [0; 16] {
        return None;
    }
    let unique_guid: [u8; 16] = slice(slot, ENT_UNIQUE_GUID)?.try_into().ok()?;

    Some(Partition {
        type_guid,
        unique_guid,
        starting_lba: le_u64(slot, ENT_STARTING_LBA)?,
        ending_lba: le_u64(slot, ENT_ENDING_LBA)?,
        attributes: le_u64(slot, ENT_ATTRIBUTES)?,
        name: decode_name(slot)?,
    })
}

fn decode_name(slot: &[u8]) -> Option<Name> {
    let raw = slice(slot, ENT_NAME_START..ENT_NAME_START + ENT_NAME_MAX_BYTES)?;
    let mut units = [0_u16; UNITS];
    for (dst, chunk) in units.iter_mut().zip(raw.as_chunks::<2>().0) {
        *dst = u16::from_le_bytes(*chunk);
    }

    Some(Name::from_units(&units))
}

fn slice(slot: &[u8], range: Range<usize>) -> Option<&[u8]> {
    slot.get(range)
}

fn le_u64(slot: &[u8], range: Range<usize>) -> Option<u64> {
    let value: [u8; 8] = slice(slot, range)?.try_into().ok()?;

    Some(u64::from_le_bytes(value))
}

fn put(slot: &mut [u8], range: Range<usize>, data: &[u8]) {
    if let Some(dst) = slot.get_mut(range) {
        dst.copy_from_slice(data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(source: &str) -> Name {
        Name::new(source).expect("valid name")
    }

    fn sample() -> Partition {
        Partition {
            type_guid: esp::EFI_GUID,
            unique_guid: [0xAB; 16],
            starting_lba: 2048,
            ending_lba: 4095,
            attributes: 0x42,
            name: name("EFI"),
        }
    }

    fn encoded(partition: &Partition) -> [u8; ENTRY_BYTES] {
        let mut slot = [0_u8; ENTRY_BYTES];
        partition.encode_into(&mut slot);

        slot
    }

    #[test]
    fn encode_then_decode_round_trips() {
        // ARRANGE
        let partition = sample();

        // ACT
        let decoded = decode_slot(&encoded(&partition)).expect("entry must decode");

        // ASSERT
        assert_eq!(decoded, partition);
    }

    #[test]
    fn decode_returns_none_for_zeroed_entry() {
        // ARRANGE
        let slot = [0_u8; ENTRY_BYTES];

        // ACT
        let decoded = decode_slot(&slot);

        // ASSERT
        assert!(decoded.is_none());
    }

    #[test]
    fn decode_reads_the_addressed_slot() {
        // ARRANGE
        let partition = sample();
        let mut entries = [0_u8; ENTRY_BYTES * 2];
        partition.encode_into(&mut entries[ENTRY_BYTES..]);

        // ACT
        let decoded = Partition::decode(2, &entries);

        // ASSERT
        assert_eq!(decoded, Some(partition));
        assert!(Partition::decode(1, &entries).is_none());
    }

    #[test]
    fn encode_writes_full_names_into_the_72_byte_field() {
        // ARRANGE
        let long = "A".repeat(UNITS);
        let partition = Partition {
            name: name(&long),
            ..sample()
        };

        // ACT
        let decoded = decode_slot(&encoded(&partition)).expect("entry must decode");

        // ASSERT
        assert_eq!(decoded.name.chars().count(), UNITS);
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

        // ACT
        let decoded = decode_slot(&encoded(&partition)).expect("entry must decode");

        // ASSERT
        assert_eq!(decoded.name, "BULK");
        assert_eq!(decoded.type_guid, LINUX_FS_GUID);
    }

    #[test]
    fn encode_into_zeroes_trailing_bytes() {
        // ARRANGE
        let partition = sample();
        let mut slot = [0xFF_u8; ENTRY_BYTES];

        // ACT
        partition.encode_into(&mut slot);

        // ASSERT
        assert_eq!(
            slot.get(ENT_NAME_START + 6..ENT_NAME_START + ENT_NAME_MAX_BYTES),
            Some(&[0_u8; 66][..])
        );
    }

    #[test]
    fn le_u64_rejects_truncated_field() {
        // ARRANGE
        let slot = [0_u8; ENTRY_BYTES];

        // ACT
        let result = le_u64(&slot, 0..4);

        // ASSERT
        assert!(result.is_none());
    }

    #[test]
    fn le_u64_rejects_out_of_range() {
        // ARRANGE
        let slot = [0_u8; ENTRY_BYTES];

        // ACT
        let result = le_u64(&slot, ENTRY_BYTES..ENTRY_BYTES + 8);

        // ASSERT
        assert!(result.is_none());
    }

    #[test]
    fn slice_rejects_out_of_range() {
        // ARRANGE
        let slot = [0_u8; ENTRY_BYTES];

        // ACT
        let result = slice(&slot, ENTRY_BYTES..ENTRY_BYTES + 8);

        // ASSERT
        assert!(result.is_none());
    }
}
