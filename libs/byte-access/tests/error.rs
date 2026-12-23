//! Integration tests for error formatting.

#[cfg(test)]
mod tests {
    use byte_access::error::ByteAccessError;

    #[test]
    fn error_messages_describe_the_failure() {
        // ARRANGE
        let truncated = ByteAccessError::Truncated {
            available: 2,
            required: 5,
        };
        let too_small = ByteAccessError::TooSmall {
            capacity: 2,
            required: 5,
        };
        let overflow = ByteAccessError::Overflow;

        // ACT
        let messages = (
            format!("{truncated}"),
            format!("{too_small}"),
            format!("{overflow}"),
        );

        // ASSERT
        assert_eq!(
            messages,
            (
                "truncated: need 5 bytes, have 2".to_owned(),
                "buffer too small: need 5 bytes, capacity 2".to_owned(),
                "offset arithmetic overflow".to_owned(),
            )
        );
    }
}
