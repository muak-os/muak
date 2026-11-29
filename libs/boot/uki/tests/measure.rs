//! Integration tests for streaming UKI section measurement records.

#[cfg(test)]
mod common;

#[cfg(test)]
mod tests {
    use sha2::{Digest as _, Sha256};
    use uki::measure::from_reader;
    use uki::section::{CMDLINE, INITRD, KERNEL};

    use crate::common::{add_section, build_test_pe};

    struct Trickle<'a> {
        data: &'a [u8],
    }

    impl std::io::Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let take = self.data.len().min(buf.len()).min(7);
            let (head, tail) = self.data.split_at(take);
            buf.get_mut(..take)
                .expect("trickle range")
                .copy_from_slice(head);
            self.data = tail;

            Ok(take)
        }
    }

    fn image(sections: &[([u8; 8], &[u8])]) -> Vec<u8> {
        let mut data = build_test_pe();
        for &(name, content) in sections {
            add_section(&mut data, name, content);
        }

        data
    }

    #[test]
    fn reads_sections_in_table_order() {
        // ARRANGE
        let data = image(&[
            (*b".cmdline", b"console=ttyS0".as_slice()),
            (*b".kernel\0", b"kernel-image".as_slice()),
            (*b".initrd\0", b"initramfs".as_slice()),
        ]);
        let mut source = data.as_slice();

        // ACT
        let records = from_reader(&mut source).expect("measure");

        // ASSERT
        let names: Vec<_> = records
            .as_slice()
            .iter()
            .map(|record| record.name)
            .collect();
        assert_eq!(names, [CMDLINE, KERNEL, INITRD]);
    }

    #[test]
    fn reads_sections_through_short_reads() {
        // ARRANGE
        let data = image(&[
            (*b".cmdline", b"console=ttyS0".as_slice()),
            (*b".kernel\0", b"kernel-image".as_slice()),
            (*b".initrd\0", b"initramfs".as_slice()),
        ]);
        let mut whole = data.as_slice();
        let expected = from_reader(&mut whole).expect("measure");
        let mut source = Trickle {
            data: data.as_slice(),
        };

        // ACT
        let records = from_reader(&mut source).expect("measure");

        // ASSERT
        assert_eq!(records.as_slice(), expected.as_slice());
    }

    #[test]
    fn measures_a_trait_object_source() {
        // ARRANGE
        let data = image(&[(*b".kernel\0", b"kernel-image".as_slice())]);
        let mut slice = data.as_slice();
        let source: &mut dyn std::io::Read = &mut slice;

        // ACT
        let records = from_reader(source).expect("measure");

        // ASSERT
        assert_eq!(records.len(), 1);
        assert_eq!(records.as_slice().first().expect("record").name, KERNEL);
    }

    #[test]
    fn section_hashes_cover_the_content_bytes() {
        // ARRANGE
        let data = image(&[
            (*b".cmdline", b"quiet".as_slice()),
            (*b".kernel\0", b"kernel-image".as_slice()),
            (*b".initrd\0", b"initramfs".as_slice()),
        ]);
        let mut source = data.as_slice();

        // ACT
        let records = from_reader(&mut source).expect("measure");

        // ASSERT
        for (record, content) in
            records
                .as_slice()
                .iter()
                .zip([b"quiet".as_slice(), b"kernel-image", b"initramfs"])
        {
            let mut expected = [0; 32];
            expected.copy_from_slice(Sha256::digest(content).as_ref());
            assert_eq!(record.hash, expected, "hash mismatch for {}", record.name);
        }
    }

    #[test]
    fn skips_unknown_sections() {
        // ARRANGE
        let data = image(&[
            (*b".text\0\0\0", b"stub-code".as_slice()),
            (*b".kernel\0", b"kernel-image".as_slice()),
            (*b".bss\0\0\0\0", b"stub-data".as_slice()),
        ]);
        let mut source = data.as_slice();

        // ACT
        let records = from_reader(&mut source).expect("measure");

        // ASSERT
        assert_eq!(records.len(), 1);
        assert_eq!(records.as_slice().first().expect("record").name, KERNEL);
    }

    #[test]
    fn rejects_duplicate_uki_sections() {
        // ARRANGE
        let data = image(&[
            (*b".kernel\0", b"first".as_slice()),
            (*b".kernel\0", b"second".as_slice()),
        ]);
        let mut source = data.as_slice();

        // ACT
        let error = from_reader(&mut source).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("duplicate"), "{error}");
    }

    #[test]
    fn rejects_missing_kernel_section() {
        // ARRANGE
        let data = image(&[(*b".cmdline", b"quiet".as_slice())]);
        let mut source = data.as_slice();

        // ACT
        let error = from_reader(&mut source).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains(".kernel"), "{error}");
    }

    #[test]
    fn rejects_truncated_images() {
        // ARRANGE
        let data = image(&[(*b".kernel\0", b"kernel-image".as_slice())]);
        // Keep the headers only, so the section content runs past the end of the source.
        let mut source = data.get(..512).expect("image prefix");

        // ACT
        let error = from_reader(&mut source).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("I/O"), "{error}");
    }

    #[test]
    fn rejects_images_truncated_inside_the_header_gap() {
        // ARRANGE
        let data = image(&[(*b".kernel\0", b"kernel-image".as_slice())]);
        // The section table ends at 368 and the content starts at 512, so 400 bytes
        // leaves the gap skip short of its 144 bytes.
        let mut source = data.get(..400).expect("image prefix");

        // ACT
        let error = from_reader(&mut source).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("truncated PE image"), "{error}");
    }

    #[test]
    fn rejects_invalid_pe_signature() {
        // ARRANGE
        let mut data = build_test_pe();
        // Corrupt the PE signature at the NT headers offset.
        data.get_mut(0x40..0x42)
            .expect("pe signature range")
            .copy_from_slice(b"XX");
        let mut source = data.as_slice();

        // ACT
        let error = from_reader(&mut source).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("PE signature"), "{error}");
    }

    #[test]
    fn rejects_short_sources() {
        // ARRANGE
        let mut source = b"short".as_slice();

        // ACT
        let error = from_reader(&mut source).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("I/O"), "{error}");
    }
}
