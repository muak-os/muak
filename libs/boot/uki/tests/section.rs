//! Integration tests for UKI section location.

#[cfg(test)]
mod common;

#[cfg(test)]
mod tests {
    use uki::section::{self, CANONICAL_ORDER, CMDLINE, INITRD, KERNEL, Locations, OSREL};

    use crate::common::{
        add_section, add_section_with_virtual_address, build_test_pe, set_section_alignment,
        set_section_raw_offset,
    };

    #[test]
    fn locate_too_small() {
        // ARRANGE
        let header = [0_u8; 63];

        // ACT
        let err = Locations::locate(&header).unwrap_err();

        // ASSERT
        assert!(err.to_string().contains("too small"), "{err}");
    }

    #[test]
    fn locate_invalid_pe() {
        // ARRANGE
        let header = [0_u8; 256];

        // ACT
        let err = Locations::locate(&header).unwrap_err();

        // ASSERT
        assert!(err.to_string().contains("invalid PE"), "{err}");
    }

    #[test]
    fn locate_missing_kernel_section() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".text\0\0\0", b"placeholder");

        // ACT
        let err = Locations::locate(&data).unwrap_err();

        // ASSERT
        assert!(err.to_string().contains(KERNEL), "{err}");
    }

    #[test]
    fn locate_kernel_only() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".kernel\0", b"kernel_data");

        // ACT
        let locations = Locations::locate(&data).expect("locate should succeed");

        // ASSERT
        assert_eq!(
            section::data(&data, locations.kernel()).expect("kernel content"),
            b"kernel_data"
        );
        assert!(locations.initrd().is_none());
        assert!(locations.cmdline().is_none());
        assert!(locations.osrel().is_none());
    }

    #[test]
    fn locate_standard_sections() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".kernel\0", b"kernel");
        add_section(&mut data, *b".initrd\0", b"initrd");
        add_section(&mut data, *b".cmdline", b"cmdline");
        add_section(&mut data, *b".osrel\0\0", b"osrel");

        // ACT
        let locations = Locations::locate(&data).expect("locate should succeed");

        // ASSERT
        assert_eq!(
            section::data(&data, locations.kernel()).expect("kernel content"),
            b"kernel"
        );
        assert_eq!(
            section::data(&data, locations.initrd().expect("initrd")).expect("initrd content"),
            b"initrd"
        );
        assert_eq!(
            section::data(&data, locations.cmdline().expect("cmdline")).expect("cmdline content"),
            b"cmdline"
        );
        assert_eq!(
            section::data(&data, locations.osrel().expect("osrel")).expect("osrel content"),
            b"osrel"
        );
    }

    #[test]
    fn locate_unrecognized_section_skipped() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".ignore\0", b"ignored");
        add_section(&mut data, *b".kernel\0", b"kernel");

        // ACT
        let locations = Locations::locate(&data).expect("locate should succeed");

        // ASSERT
        assert_eq!(
            section::data(&data, locations.kernel()).expect("kernel content"),
            b"kernel"
        );
    }

    #[test]
    fn locate_uses_raw_offsets_when_addresses_diverge() {
        // ARRANGE
        let mut data = build_test_pe();
        set_section_alignment(&mut data, 4096);
        add_section_with_virtual_address(&mut data, *b".kernel\0", b"kernel", 512, 4096);
        add_section_with_virtual_address(&mut data, *b".initrd\0", b"initrd", 1024, 8192);
        let header = data.get(..0x200).expect("header slice");

        // ACT
        let locations = Locations::locate(header).expect("locate should succeed");

        // ASSERT
        assert_eq!(locations.kernel(), 512..518);
        assert_eq!(locations.initrd(), Some(1024..1030));
        assert_eq!(
            section::data(&data, locations.kernel()).expect("kernel content"),
            b"kernel"
        );
        assert_eq!(
            section::data(&data, locations.initrd().expect("initrd")).expect("initrd content"),
            b"initrd"
        );
    }

    #[test]
    fn locate_rejects_duplicate_section() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".kernel\0", b"kernel");
        add_section(&mut data, *b".kernel\0", b"kernel");

        // ACT
        let err = Locations::locate(&data).unwrap_err();

        // ASSERT
        assert!(err.to_string().contains("duplicate"), "{err}");
    }

    #[test]
    fn locate_rejects_zero_raw_offset() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".kernel\0", b"kernel");
        set_section_raw_offset(&mut data, 0, 0);

        // ACT
        let err = Locations::locate(&data).unwrap_err();

        // ASSERT
        assert!(
            err.to_string().contains("precedes the section table"),
            "{err}"
        );
    }

    #[test]
    fn locate_rejects_raw_offset_inside_headers() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".kernel\0", b"kernel");
        set_section_raw_offset(&mut data, 0, 0x40);

        // ACT
        let err = Locations::locate(&data).unwrap_err();

        // ASSERT
        assert!(
            err.to_string().contains("precedes the section table"),
            "{err}"
        );
    }

    #[test]
    fn locate_zero_size_cmdline_is_absent() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".kernel\0", b"kernel");
        add_section(&mut data, *b".cmdline", b"");

        // ACT
        let locations = Locations::locate(&data).expect("locate should succeed");

        // ASSERT
        assert!(locations.cmdline().is_none());
    }

    #[test]
    fn locate_zero_size_kernel_is_missing() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".kernel\0", b"");

        // ACT
        let err = Locations::locate(&data).unwrap_err();

        // ASSERT
        assert!(err.to_string().contains(KERNEL), "{err}");
    }

    #[test]
    fn data_rejects_out_of_bounds_range() {
        // ARRANGE
        let data = build_test_pe();

        // ACT
        let err = section::data(&data, 9000..9001).unwrap_err();

        // ASSERT
        assert!(err.to_string().contains("out of bounds"), "{err}");
    }

    #[test]
    fn data_rejects_inverted_range() {
        // ARRANGE
        let data = build_test_pe();
        let start = u64::try_from(data.len()).expect("length") + 10;
        let end = start - 20;

        // ACT
        let err = section::data(&data, start..end).unwrap_err();

        // ASSERT
        assert!(err.to_string().contains("invalid section range"), "{err}");
    }

    #[test]
    fn iter_kernel_only() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".kernel\0", b"kern");
        let locations = Locations::locate(&data).expect("locate should succeed");

        // ACT
        let items: Vec<_> = locations.iter().collect();

        // ASSERT
        assert_eq!(items, vec![(KERNEL, 512_u64..516)]);
        assert_eq!(
            section::data(&data, locations.kernel()).expect("kernel content"),
            b"kern"
        );
    }

    #[test]
    fn iter_all_present_canonical_order() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".osrel\0\0", b"o");
        add_section(&mut data, *b".initrd\0", b"i");
        add_section(&mut data, *b".kernel\0", b"k");
        add_section(&mut data, *b".cmdline", b"c");
        let locations = Locations::locate(&data).expect("locate should succeed");

        // ACT
        let names: Vec<&str> = locations.iter().map(|(name, _range)| name).collect();

        // ASSERT
        assert_eq!(names, CANONICAL_ORDER.to_vec());
    }

    #[test]
    fn iter_all_present_ranges_match_content() {
        // ARRANGE
        let mut data = build_test_pe();
        add_section(&mut data, *b".kernel\0", b"kern");
        add_section(&mut data, *b".initrd\0", b"initrd");
        add_section(&mut data, *b".cmdline", b"quiet");
        add_section(&mut data, *b".osrel\0\0", b"1.2.3");
        let locations = Locations::locate(&data).expect("locate should succeed");

        // ACT
        let items: Vec<(&str, &[u8])> = locations
            .iter()
            .map(|(name, range)| (name, section::data(&data, range).expect("section content")))
            .collect();

        // ASSERT
        assert_eq!(
            items,
            vec![
                (CMDLINE, &b"quiet"[..]),
                (INITRD, &b"initrd"[..]),
                (KERNEL, &b"kern"[..]),
                (OSREL, &b"1.2.3"[..]),
            ]
        );
    }

    #[test]
    fn canonical_order_is_alphabetical() {
        // ARRANGE
        let mut sorted = CANONICAL_ORDER;

        // ACT
        sorted.sort_unstable();

        // ASSERT
        assert_eq!(CANONICAL_ORDER, sorted);
    }
}
