//! Integration tests for the feature-free public API of the mbr library.

#[cfg(test)]
mod tests {
    use mbr::{
        MBR_BOOT_SIGNATURE, MBR_BYTES, MBR_EFI_SYSTEM_TYPE, MBR_ENTRIES, MBR_ENTRY_SIZE,
        MBR_PARTITION_ENTRY_OFFSET, PartitionEntry, bytes, write,
    };

    fn efi_entry() -> PartitionEntry {
        PartitionEntry {
            bootable: true,
            partition_type: MBR_EFI_SYSTEM_TYPE,
            starting_lba: 2048,
            size_lba: 4096,
        }
    }

    #[test]
    fn write_emits_a_full_sector_with_signature_and_entry_type() {
        // ARRANGE
        let entry = efi_entry();
        let mut entries = [None; MBR_ENTRIES];
        entries[0] = Some(entry);
        let mut sector = Vec::new();

        // ACT
        write(&mut sector, &entries).expect("write must succeed");

        // ASSERT
        assert_eq!(sector.len(), MBR_BYTES);
        assert_eq!(
            sector.get(MBR_BYTES - 2..MBR_BYTES),
            Some(MBR_BOOT_SIGNATURE.as_slice())
        );
        assert_eq!(
            sector.get(MBR_PARTITION_ENTRY_OFFSET + 4),
            Some(&MBR_EFI_SYSTEM_TYPE)
        );
    }

    #[test]
    fn entry_to_bytes_embeds_the_entry_fields() {
        // ARRANGE
        let entry = efi_entry();

        // ACT
        let encoded = entry.to_bytes();

        // ASSERT
        assert_eq!(encoded.len(), MBR_ENTRY_SIZE);
        assert_eq!(encoded.first(), Some(&u8::from(entry.bootable)));
        assert_eq!(encoded.get(4), Some(&entry.partition_type));
        assert_eq!(
            encoded.get(8..12),
            Some(entry.starting_lba.to_le_bytes().as_slice())
        );
        assert_eq!(
            encoded.get(12..16),
            Some(entry.size_lba.to_le_bytes().as_slice())
        );
    }

    #[test]
    fn bytes_embeds_the_entry_and_the_signature() {
        // ARRANGE
        let entry = efi_entry();

        // ACT
        let sector = bytes(&entry);

        // ASSERT
        assert_eq!(sector.len(), MBR_BYTES);
        assert_eq!(
            sector.get(MBR_PARTITION_ENTRY_OFFSET + 4),
            Some(&MBR_EFI_SYSTEM_TYPE)
        );
        assert_eq!(
            sector.get(MBR_BYTES - 2..MBR_BYTES),
            Some(MBR_BOOT_SIGNATURE.as_slice())
        );
    }
}
