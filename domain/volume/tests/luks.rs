//! LUKS2 formatting of an encrypted volume.

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Read as _;

    use disk::role::Role;
    use tempfile::NamedTempFile;
    use volume::luks;

    // Device size holding the LUKS2 header pair and its keyslot area.
    const DEVICE_SIZE: u64 = 32 * 1024 * 1024;

    // Bytes of the primary header read by the assertions.
    const HEADER_BYTES: usize = 72;

    // Magic bytes opening every LUKS2 header.
    const LUKS2_MAGIC: &[u8] = b"LUKS\xba\xbe";

    // Offset of the 48 byte label inside a LUKS2 binary header.
    const LABEL_OFFSET: usize = 24;

    // Bytes of the label compared by the assertion.
    const LABEL_BYTES: usize = 5;

    #[test]
    fn format_writes_a_luks2_header() {
        // ARRANGE
        let image = NamedTempFile::new().expect("temp file");
        image.as_file().set_len(DEVICE_SIZE).expect("resize");
        let device = image.path().to_str().expect("utf-8 path");

        // ACT
        luks::format(Role::State, device, &[0x42; 64]).expect("format must succeed");

        // ASSERT
        let mut header = [0_u8; HEADER_BYTES];
        File::open(image.path())
            .expect("reopen")
            .read_exact(&mut header)
            .expect("read the header");

        assert_eq!(
            &header[..LUKS2_MAGIC.len()],
            LUKS2_MAGIC,
            "a formatted device starts with LUKS2"
        );
        let label = &header[LABEL_OFFSET..LABEL_OFFSET + LABEL_BYTES];
        assert_eq!(label, b"STATE", "the header carries the role label");
    }
}
