//! btrfs formatting of an encrypted volume.

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Read as _;

    use disk::role::Role;
    use tempfile::NamedTempFile;
    use volume::fs;

    // Device size large enough for the btrfs mkfs layouts.
    const DEVICE_SIZE: u64 = 256 * 1024 * 1024;

    // Offset of the primary btrfs superblock.
    const SUPERBLOCK_OFFSET: usize = 0x1_0000;

    // Offset of the btrfs magic inside the superblock.
    const MAGIC_OFFSET: usize = 0x40;

    // Offset of the 256 byte label inside the superblock.
    const LABEL_OFFSET: usize = 0x12B;

    // Bytes of the label compared by the assertion.
    const LABEL_BYTES: usize = 5;

    // Superblock bytes read by the assertions, past the label start.
    const SUPERBLOCK_BYTES: usize = LABEL_OFFSET + LABEL_BYTES;

    // Scratch buffer size used to skip to the superblock without seeking.
    const CHUNK: usize = 4096;

    // Magic bytes of every btrfs superblock.
    const BTRFS_MAGIC: &[u8] = b"_BHRfS_M";

    #[test]
    fn format_writes_a_btrfs_superblock() {
        // ARRANGE
        let image = NamedTempFile::new().expect("temp file");
        image.as_file().set_len(DEVICE_SIZE).expect("resize");
        let device = image.path().to_str().expect("utf-8 path");

        // ACT
        fs::format(Role::State, device).expect("format must succeed");

        // ASSERT
        let mut file = File::open(image.path()).expect("reopen");
        let mut scratch = [0_u8; CHUNK];
        let mut remaining = SUPERBLOCK_OFFSET;
        while remaining > 0 {
            let len = remaining.min(CHUNK);
            file.read_exact(&mut scratch[..len])
                .expect("skip to the superblock");
            remaining -= len;
        }

        let mut superblock = [0_u8; SUPERBLOCK_BYTES];
        file.read_exact(&mut superblock)
            .expect("read the superblock head");

        assert_eq!(
            &superblock[MAGIC_OFFSET..MAGIC_OFFSET + BTRFS_MAGIC.len()],
            BTRFS_MAGIC,
            "a formatted device carries the magic"
        );
        let label = &superblock[LABEL_OFFSET..LABEL_OFFSET + LABEL_BYTES];
        assert_eq!(label, b"STATE", "the superblock carries the role label");
    }
}
