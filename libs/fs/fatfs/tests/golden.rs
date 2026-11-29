mod common;

#[cfg(test)]
mod tests {
    use fatfs::builder;
    use fatfs::types::MIN_IMAGE_SIZE;

    use crate::common::{
        RASPBERRY_PI_DTBS, Volume, assert_conformant, assert_contents, build_image,
    };

    const IMAGE_LEN: usize = 34_089_472;
    const BOOT_HEADER: &[u8] = b"\xEB\x58\x90\x4D\x53\x57\x49\x4E\x34\x2E\x31\x00\x02\x01\x08\x00";
    const ROOT_GROUP: &[u8] = b"\x4D\x55\x41\x4B\x4F\x53\x20\x20\x20\x20\x20\x08\x00\x00\x00\x00\
        \x21\x00\x21\x00\x00\x00\x00\x00\x21\x00\x00\x00\x00\x00\x00\x00";

    const EMPTY_FORMAT_CRC: u32 = 0x8316_7D44;
    const EMPTY_FORMAT_FAT: &[u8] =
        b"\xF8\xFF\xFF\x0F\xFF\xFF\xFF\x0F\xFF\xFF\xFF\x0F\x00\x00\x00\x00";
    const EMPTY_FORMAT_CHILD: &[u8] = &[0_u8; 32];
    const FLAT_DTBS_CRC: u32 = 0x810B_807C;
    const FLAT_DTBS_FAT: &[u8] =
        b"\xF8\xFF\xFF\x0F\xFF\xFF\xFF\x0F\x03\x00\x00\x00\x04\x00\x00\x00";
    const FLAT_DTBS_CHILD: &[u8] = b"\x42\x2E\x00\x64\x00\x74\x00\x62\x00\x00\x00\x0F\x00\x79\
        \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";
    const NESTED_ESP_CRC: u32 = 0x5E90_9A06;
    const NESTED_ESP_FAT: &[u8] =
        b"\xF8\xFF\xFF\x0F\xFF\xFF\xFF\x0F\xFF\xFF\xFF\x0F\xFF\xFF\xFF\x0F";
    const NESTED_ESP_CHILD: &[u8] =
        b"\x45\x46\x49\x20\x20\x20\x20\x20\x20\x20\x20\x10\x00\x00\x00\x00\
        \x21\x00\x21\x00\x00\x00\x00\x00\x21\x00\x03\x00\x00\x00\x00\x00";
    const COLLISIONS_CRC: u32 = 0x684D_CA2B;
    const COLLISIONS_FAT: &[u8] =
        b"\xF8\xFF\xFF\x0F\xFF\xFF\xFF\x0F\xFF\xFF\xFF\x0F\x04\x00\x00\x00";
    const COLLISIONS_CHILD: &[u8] = b"\x42\x2D\x00\x62\x00\x2E\x00\x64\x00\x74\x00\x0F\x00\x51\x62\
        \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";

    #[test]
    fn empty_format_is_frozen() {
        // ARRANGE
        let image = empty_format();

        // ACT
        let crc = crc32c::crc32c(&image);

        // ASSERT
        assert_frozen(&image, EMPTY_FORMAT_FAT, EMPTY_FORMAT_CHILD);
        // format does not pad, so the crc also covers the caller's zero fill
        assert_eq!(crc, EMPTY_FORMAT_CRC, "empty format crc");
        assert_conformant(&Volume::new(&image));
    }

    #[test]
    fn flat_dtbs_are_frozen() {
        // ARRANGE
        let (image, payloads) = flat_dtbs();
        let files: Vec<(&str, &[u8])> = RASPBERRY_PI_DTBS
            .iter()
            .zip(&payloads)
            .map(|(&name, payload)| (name, payload.as_slice()))
            .collect();

        // ACT
        let crc = crc32c::crc32c(&image);

        // ASSERT
        // 0-byte files share the frozen first-cluster field, so assert_chains is not applicable
        assert_frozen(&image, FLAT_DTBS_FAT, FLAT_DTBS_CHILD);
        assert_eq!(crc, FLAT_DTBS_CRC, "flat dtbs crc");
        assert_contents(&Volume::new(&image), &files);
    }

    #[test]
    fn nested_esp_is_frozen() {
        // ARRANGE
        let image = nested_esp();

        // ACT
        let crc = crc32c::crc32c(&image);

        // ASSERT
        assert_frozen(&image, NESTED_ESP_FAT, NESTED_ESP_CHILD);
        assert_eq!(crc, NESTED_ESP_CRC, "nested esp crc");
    }

    #[test]
    fn collisions_and_edges_are_frozen() {
        // ARRANGE
        let image = collisions_and_edges();

        // ACT
        let crc = crc32c::crc32c(&image);

        // ASSERT
        // 0-byte files share the frozen first-cluster field, so assert_chains is not applicable
        assert_frozen(&image, COLLISIONS_FAT, COLLISIONS_CHILD);
        assert_eq!(crc, COLLISIONS_CRC, "collisions crc");
        assert!(
            Volume::new(&image)
                .entries()
                .iter()
                .any(|entry| entry.long_name == "File with very long filename.ext"),
            "the long file name must survive the collision handling"
        );
    }

    #[test]
    fn nested_esp_build_is_deterministic() {
        // ARRANGE
        let first = nested_esp();

        // ACT
        let second = nested_esp();

        // ASSERT
        assert_eq!(
            first, second,
            "identical inputs must produce identical images"
        );
    }

    #[test]
    fn golden_crc_detects_a_flipped_byte() {
        // ARRANGE
        let mut flipped = nested_esp();
        // The last byte sits in the unallocated tail that only the whole-image crc pins.
        let last = flipped.len().saturating_sub(1);
        let slot = flipped.get_mut(last).expect("the image has a tail");
        *slot ^= 0xFF;

        // ACT
        let crc = crc32c::crc32c(&flipped);

        // ASSERT
        assert_ne!(crc, NESTED_ESP_CRC, "one flipped byte must change the crc");
    }

    fn assert_frozen(image: &[u8], fat: &[u8], child: &[u8]) {
        assert_eq!(image.len(), IMAGE_LEN, "image length");
        assert_eq!(image.get(..16), Some(BOOT_HEADER), "boot header");
        assert_eq!(first_fat(image), fat, "first FAT entries");
        assert_eq!(root_group(image), ROOT_GROUP, "root entry group");
        assert_eq!(first_child(image), child, "first root child entry");
    }

    fn empty_format() -> Vec<u8> {
        let mut image = vec![0_u8; usize::try_from(MIN_IMAGE_SIZE).unwrap_or(0)];
        let mut sink = image.as_mut_slice();

        builder::format(&mut sink, MIN_IMAGE_SIZE).expect("format must succeed");

        image
    }

    fn flat_dtbs() -> (Vec<u8>, Vec<Vec<u8>>) {
        let payloads: Vec<Vec<u8>> = (0..RASPBERRY_PI_DTBS.len())
            .map(|index| payload(u8::try_from(index).unwrap_or(0), flat_length(index)))
            .collect();
        let files: Vec<(&str, &[u8])> = RASPBERRY_PI_DTBS
            .iter()
            .zip(&payloads)
            .map(|(&name, payload)| (name, payload.as_slice()))
            .collect();

        (build_image(&files), payloads)
    }

    fn nested_esp() -> Vec<u8> {
        let names = [
            "EFI/BOOT/BOOTAA64.EFI",
            "EFI/BOOT/grub.cfg",
            "EFI/deep/a/b/c/d/e/f/g.txt",
            "config.txt",
        ];
        let lengths = [20_000_usize, 41, 9_000, 13];
        let payloads: Vec<Vec<u8>> = lengths
            .iter()
            .enumerate()
            .map(|(index, &len)| payload(u8::try_from(index).unwrap_or(0), len))
            .collect();
        let files: Vec<(&str, &[u8])> = names
            .iter()
            .zip(&payloads)
            .map(|(&name, payload)| (name, payload.as_slice()))
            .collect();

        build_image(&files)
    }

    fn collisions_and_edges() -> Vec<u8> {
        let names = [
            "bcm2711-rpi-4-b.dtb",
            "BCM271~1.DTB",
            "CONFIG.TXT",
            "config.txt",
            "File with very long filename.ext",
            "a.bin",
        ];
        let lengths = [4_097_usize, 512, 300, 0, 77, 0];
        let payloads: Vec<Vec<u8>> = lengths
            .iter()
            .enumerate()
            .map(|(index, &len)| payload(u8::try_from(index).unwrap_or(0), len))
            .collect();
        let files: Vec<(&str, &[u8])> = names
            .iter()
            .zip(&payloads)
            .map(|(&name, payload)| (name, payload.as_slice()))
            .collect();

        build_image(&files)
    }

    fn payload(seed: u8, len: usize) -> Vec<u8> {
        (0..len)
            .map(|index| {
                let index = u8::try_from(index & 0xFF).unwrap_or(0);
                seed.wrapping_mul(37).wrapping_add(index)
            })
            .collect()
    }

    fn flat_length(index: usize) -> usize {
        match index {
            0 => 0,
            1 => 1,
            2 => 511,
            3 => 512,
            4 => 4_096,
            5 => 4_097,
            6 => 0x0001_0000,
            _ => 512_usize.saturating_mul(index.saturating_add(1)),
        }
    }

    fn first_fat(image: &[u8]) -> &[u8] {
        let volume = Volume::new(image);
        let start = volume
            .reserved_sectors()
            .saturating_mul(volume.bytes_per_sector());

        image.get(start..start.saturating_add(16)).unwrap_or(&[])
    }

    fn root_group(image: &[u8]) -> &[u8] {
        let start = Volume::new(image).data_offset();

        image.get(start..start.saturating_add(32)).unwrap_or(&[])
    }

    fn first_child(image: &[u8]) -> &[u8] {
        let start = Volume::new(image).data_offset().saturating_add(32);

        image.get(start..start.saturating_add(32)).unwrap_or(&[])
    }
}
