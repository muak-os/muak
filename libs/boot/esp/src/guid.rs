//! EFI System Partition type GUID matching.

// Canonical text form of EFI_GUID: the first three fields print big endian.
const CANONICAL_TEXT: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";

/// Returns `true` when the partition type GUID is the EFI System Partition type.
#[must_use = "callers must branch on the partition type"]
pub const fn is_esp(type_guid: &str) -> bool {
    type_guid.eq_ignore_ascii_case(CANONICAL_TEXT)
}

#[cfg(test)]
mod tests {
    use core::fmt::Write as _;

    use super::*;
    use crate::EFI_GUID;

    const TEXT_ORDER: [usize; 16] = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15];

    const fn separator(position: usize) -> &'static str {
        if matches!(position, 4 | 6 | 8 | 10) {
            "-"
        } else {
            ""
        }
    }

    #[test]
    fn canonical_text_matches_efi_guid() {
        // ARRANGE
        let mut text = String::new();

        // ACT
        for (position, index) in TEXT_ORDER.iter().enumerate() {
            text.push_str(separator(position));
            let byte = EFI_GUID
                .get(*index)
                .copied()
                .expect("order stays in EFI_GUID");
            write!(text, "{byte:02X}").expect("writing to a String cannot fail");
        }

        // ASSERT
        assert_eq!(text, CANONICAL_TEXT);
    }

    #[test]
    fn accepts_esp_guid() {
        // ARRANGE
        let guid = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";

        // ACT
        let result = is_esp(guid);

        // ASSERT
        assert!(result);
    }

    #[test]
    fn accepts_lowercase_esp_guid() {
        // ARRANGE
        let guid = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";

        // ACT
        let result = is_esp(guid);

        // ASSERT
        assert!(result);
    }

    #[test]
    fn rejects_non_esp_guid() {
        // ARRANGE
        let guid = "11111111-1111-1111-1111-111111111111";

        // ACT
        let result = is_esp(guid);

        // ASSERT
        assert!(!result);
    }

    #[test]
    fn rejects_guid_of_wrong_length() {
        // ARRANGE
        let guid = "C12A7328-F81F-11D2-B4B-00A0C93EC93B";

        // ACT
        let result = is_esp(guid);

        // ASSERT
        assert!(!result);
    }
}
