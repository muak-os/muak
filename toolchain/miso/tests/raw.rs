//! Integration tests for raw GPT disk image building.

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use esp::arch::Arch;
    use esp::layout::compute;
    use esp::{EFI_GUID, FileMeta};
    use miso::raw;
    use parttable::gpt::io;
    use parttable::gpt::layout::ALIGN_1_MIB_SECTORS;
    use parttable::gpt::protective::MBR_TYPE;
    use parttable::gpt::table::ENTRIES_BYTES;

    const GPT_HEADER_OFFSET: usize = 512;
    const GPT_DISK_GUID_OFFSET: usize = 56;

    fn fake_uki(size: usize) -> Vec<u8> {
        let mut uki = Vec::with_capacity(size);
        uki.extend_from_slice(b"MZ");
        uki.resize(size, 0xCC);

        uki
    }

    fn byte_at(data: &[u8], offset: usize) -> u8 {
        data.get(offset).copied().expect("byte must exist")
    }

    fn guid_at(data: &[u8], offset: usize) -> [u8; 16] {
        let mut guid = [0_u8; 16];
        let bytes = data
            .get(offset..offset.saturating_add(guid.len()))
            .expect("guid bytes must exist");
        guid.copy_from_slice(bytes);

        guid
    }

    fn version(guid: &[u8; 16]) -> u8 {
        guid.get(7).copied().unwrap_or(0).wrapping_shr(4)
    }

    fn variant(guid: &[u8; 16]) -> u8 {
        guid.get(8).copied().unwrap_or(0) & 0xC0
    }

    fn build_raw(size: usize) -> Vec<u8> {
        build_raw_with_plan(size).0
    }

    fn build_raw_with_plan(size: usize) -> (Vec<u8>, raw::Plan) {
        let uki_data = fake_uki(size);
        let uki_size = u64::try_from(uki_data.len()).unwrap_or(u64::MAX);
        let mut cursor = Cursor::new(uki_data);

        let files = &[FileMeta::new(Arch::X86_64.boot_path(), uki_size)];
        let layout = compute(files).expect("compute layout");
        let planned = raw::plan(&layout, &[]).expect("raw::plan must succeed");
        let mut out = Cursor::new(Vec::new());
        let mut readers: Vec<&mut dyn std::io::Read> = vec![&mut cursor];
        raw::write(&planned, &layout, &mut readers, &mut [], &mut out)
            .expect("raw::write must succeed");

        (out.into_inner(), planned)
    }

    #[test]
    fn plan_size_matches_the_emitted_image() {
        // ARRANGE
        let sizes = [0, 1, 512, 1024, 4096];

        // ACT & ASSERT
        for size in sizes {
            let (img, planned) = build_raw_with_plan(size);
            assert_eq!(
                usize::try_from(planned.size()).unwrap_or(0),
                img.len(),
                "planned size must match the emitted image for a {size}-byte UKI"
            );
        }
    }

    #[test]
    fn has_valid_gpt() {
        // ARRANGE / ACT
        let img = build_raw(1024);

        // ASSERT
        let mut cursor = Cursor::new(img);
        let mut entries = [0_u8; ENTRIES_BYTES];
        let gpt = io::read(&mut cursor, &mut entries).expect("image must contain a valid GPT");
        assert!(
            gpt.has_used_partitions(),
            "GPT must have at least one partition"
        );
    }

    #[test]
    fn has_protective_mbr() {
        // ARRANGE / ACT
        let img = build_raw(512);

        // ASSERT
        assert_eq!(byte_at(&img, 510), 0x55);
        assert_eq!(byte_at(&img, 511), 0xAA);
        assert_eq!(byte_at(&img, 450), MBR_TYPE);
    }

    #[test]
    fn esp_partition_has_efi_guid() {
        // ARRANGE / ACT
        let img = build_raw(1024);

        // ASSERT
        let mut cursor = Cursor::new(img);
        let mut entries = [0_u8; ENTRIES_BYTES];
        let gpt = io::read(&mut cursor, &mut entries).expect("valid GPT");
        let part = gpt.partition(1).expect("must have partition");
        assert_eq!(part.type_guid, EFI_GUID);
    }

    #[test]
    fn disk_and_partition_guids_are_the_baked_constants() {
        // ARRANGE
        let img = build_raw(1024);
        let mut cursor = Cursor::new(&img);
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let gpt = io::read(&mut cursor, &mut entries).expect("valid GPT");
        let part = gpt.partition(1).expect("must have partition");
        let disk_guid = guid_at(&img, GPT_HEADER_OFFSET.saturating_add(GPT_DISK_GUID_OFFSET));

        // ASSERT
        assert_eq!(
            disk_guid,
            raw::IMAGE_DISK_GUID,
            "the disk GUID must be baked into the image"
        );
        assert_eq!(
            part.unique_guid,
            raw::IMAGE_PARTITION_GUID,
            "the ESP PARTUUID must be baked into the image"
        );
    }

    #[test]
    fn baked_guids_are_valid_version_4() {
        // ARRANGE
        let guids = [raw::IMAGE_DISK_GUID, raw::IMAGE_PARTITION_GUID];

        // ACT / ASSERT
        for guid in guids {
            assert_eq!(version(&guid), 4, "version nibble must be 4");
            assert_eq!(variant(&guid), 0x80, "variant must be RFC 4122");
            assert_ne!(guid, [0_u8; 16], "the nil GUID is a sentinel");
            assert_ne!(guid, [0xff_u8; 16], "the all-ones GUID is a sentinel");
        }
        assert_ne!(
            raw::IMAGE_DISK_GUID,
            raw::IMAGE_PARTITION_GUID,
            "the disk and partition GUIDs must differ"
        );
    }

    #[test]
    fn disk_size_is_sector_aligned() {
        // ARRANGE / ACT
        let img = build_raw(4096);

        // ASSERT
        assert_eq!(
            img.len().rem_euclid(512),
            0,
            "disk image size must be sector-aligned"
        );
    }

    #[test]
    fn partition_name_is_efi() {
        // ARRANGE / ACT
        let img = build_raw(512);

        // ASSERT
        let mut cursor = Cursor::new(img);
        let mut entries = [0_u8; ENTRIES_BYTES];
        let gpt = io::read(&mut cursor, &mut entries).expect("valid GPT");
        let part = gpt.partition(1).expect("must have partition");
        assert_eq!(part.name, "EFI");
    }

    #[test]
    fn x86_64_produces_valid_gpt() {
        // ARRANGE / ACT
        let img = build_raw(1024);

        // ASSERT
        let mut cursor = Cursor::new(img);
        let mut entries = [0_u8; ENTRIES_BYTES];
        let gpt = io::read(&mut cursor, &mut entries).expect("valid GPT");
        assert!(gpt.has_used_partitions());
    }

    #[test]
    fn large_esp_content_grows_the_disk_image() {
        // ARRANGE
        let uki_data = fake_uki(1024);
        let uki_size = u64::try_from(uki_data.len()).unwrap_or(u64::MAX);
        let mut uki_cursor = Cursor::new(uki_data);

        let extra_data = vec![0x5A_u8; 2 * 1024 * 1024];
        let extra_size = u64::try_from(extra_data.len()).unwrap_or(u64::MAX);
        let mut extra_cursor = Cursor::new(extra_data);

        let files = &[
            FileMeta::new(Arch::X86_64.boot_path(), uki_size),
            FileMeta::new("assets/rootfs.img", extra_size),
        ];
        let layout = compute(files).expect("compute layout");
        let planned = raw::plan(&layout, &[]).expect("raw::plan must succeed");

        // ACT
        let mut out = Cursor::new(Vec::new());
        let mut readers: Vec<&mut dyn std::io::Read> = vec![&mut uki_cursor, &mut extra_cursor];
        raw::write(&planned, &layout, &mut readers, &mut [], &mut out)
            .expect("raw::write must succeed");
        let img = out.into_inner();

        // ASSERT
        let mut cursor = Cursor::new(&img);
        let mut entries = [0_u8; ENTRIES_BYTES];
        let gpt = io::read(&mut cursor, &mut entries).expect("image must contain a valid GPT");
        let part = gpt.partition(1).expect("must have partition");
        let one_mib = usize::try_from(ALIGN_1_MIB_SECTORS * 512).expect("1 MiB must fit in usize");

        assert_eq!(part.type_guid, EFI_GUID);
        assert_eq!(part.name, "EFI");
        assert_eq!(part.starting_lba.rem_euclid(ALIGN_1_MIB_SECTORS), 0);
        assert_eq!(
            img.len().rem_euclid(one_mib),
            0,
            "raw disk size must grow in 1 MiB steps"
        );
        assert!(
            img.len() > one_mib * 2,
            "large ESP content must force the raw disk beyond the 2 MiB minimum"
        );
    }
}
