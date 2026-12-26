//! Error types for granola API models and codecs.

/// Error returned when a health wire string is not recognized.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the Health model it parses"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("unknown health value")]
pub struct ParseHealthError;

/// Error returned when a syslog priority number cannot be mapped to a level.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the Level model it parses"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("unknown log level priority")]
pub struct ParseLevelError;

/// Error returned when a notify message cannot be encoded into a buffer.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the Encode operation it fails"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EncodeError {
    /// The destination buffer is smaller than the encoded message.
    #[error("notify buffer is too small")]
    BufferTooSmall,
}

/// Error returned when a notify datagram payload cannot be decoded.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the Decode operation it fails"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// The payload is not valid UTF-8.
    #[error("notify payload is not valid UTF-8")]
    InvalidUtf8,
    /// The payload has no `SERVICE_NAME` field.
    #[error("notify payload is missing SERVICE_NAME")]
    MissingServiceName,
    /// The payload has no recognized message body.
    #[error("notify payload has no recognized message body")]
    MissingMessage,
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::string::ToString as _;
    use core::error::Error;

    use super::*;

    #[test]
    fn parse_error_display_and_error_trait() {
        // ARRANGE
        let error = ParseHealthError;

        // ACT
        let rendered = error.to_string();
        let as_error: &dyn Error = &error;

        // ASSERT
        assert_eq!(rendered, "unknown health value");
        assert_eq!(as_error.to_string(), "unknown health value");
    }

    #[test]
    fn parse_level_error_display_and_error_trait() {
        // ARRANGE
        let error = ParseLevelError;

        // ACT
        let rendered = error.to_string();
        let as_error: &dyn Error = &error;

        // ASSERT
        assert_eq!(rendered, "unknown log level priority");
        assert_eq!(as_error.to_string(), "unknown log level priority");
    }

    #[test]
    fn encode_error_display_and_error_trait() {
        // ARRANGE
        let error = EncodeError::BufferTooSmall;

        // ACT
        let rendered = error.to_string();
        let as_error: &dyn Error = &error;

        // ASSERT
        assert_eq!(rendered, "notify buffer is too small");
        assert_eq!(as_error.to_string(), "notify buffer is too small");
    }

    #[test]
    fn decode_error_display_and_error_trait() {
        // ARRANGE
        let cases = [
            (
                DecodeError::InvalidUtf8,
                "notify payload is not valid UTF-8",
            ),
            (
                DecodeError::MissingServiceName,
                "notify payload is missing SERVICE_NAME",
            ),
            (
                DecodeError::MissingMessage,
                "notify payload has no recognized message body",
            ),
        ];

        // ACT & ASSERT
        for (error, expected) in cases {
            let as_error: &dyn Error = &error;
            assert_eq!(error.to_string(), expected);
            assert_eq!(as_error.to_string(), expected);
        }
    }
}
