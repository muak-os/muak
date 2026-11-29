//! Integration tests for PE alignment rounding.

#[cfg(test)]
mod tests {
    use uki::align::{to, up};
    use uki::error::UkiError;

    #[test]
    fn align_to_zero_alignment_returns_value() {
        // ARRANGE
        let test_cases = [
            (100_u32, 0_u32, 100_u32),
            (0, 0, 0),
            (u32::MAX, 0, u32::MAX),
        ];

        // ACT & ASSERT
        for (value, alignment, expected) in test_cases {
            assert_eq!(to(value, alignment), expected);
        }
    }

    #[test]
    fn align_to_rounds_up() {
        // ARRANGE
        let test_cases = [
            (1_u32, 4_u32, 4_u32),
            (100, 4, 100),
            (101, 4, 104),
            (4095, 4096, 4096),
            (512, 512, 512),
            (513, 512, 1024),
        ];

        // ACT & ASSERT
        for (value, alignment, expected) in test_cases {
            assert_eq!(to(value, alignment), expected);
        }
    }

    #[test]
    fn align_up_rejects_zero_alignment() {
        // ARRANGE
        let value = 5_usize;
        let alignment = 0_usize;

        // ACT
        let result = up(value, alignment);

        // ASSERT
        assert!(matches!(result, Err(UkiError::InvalidPe(_))));
    }

    #[test]
    fn align_up_rounds_up() {
        // ARRANGE
        let test_cases = [(9_usize, 8_usize, 16_usize), (0, 8, 0), (16, 8, 16)];

        // ACT & ASSERT
        for (value, alignment, expected) in test_cases {
            assert_eq!(up(value, alignment).unwrap(), expected);
        }
    }

    #[test]
    fn align_up_rejects_overflow() {
        // ARRANGE
        let value = usize::MAX;
        let alignment = 8_usize;

        // ACT
        let result = up(value, alignment);

        // ASSERT
        assert!(matches!(result, Err(UkiError::Overflow(_))));
    }
}
