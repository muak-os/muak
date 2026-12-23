//! Integration tests for error formatting.

#[cfg(test)]
mod tests {
    #[test]
    fn error_messages_describe_the_failure() {
        // ARRANGE
        let truncated = byte_access::error::ByteAccessError::Truncated {
            available: 2,
            required: 5,
        };
        let too_small = byte_access::error::ByteAccessError::TooSmall {
            capacity: 2,
            required: 5,
        };
        let overflow = byte_access::error::ByteAccessError::Overflow;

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
