//! Integration tests for `AtomicError` formatting and error chaining.

#[cfg(test)]
mod tests {
    use core::convert::Infallible;
    use core::error::Error as _;
    use std::path::PathBuf;

    use fs_atomic_linux::AtomicError;

    #[test]
    fn short_read_display_and_source() {
        // ARRANGE
        let error: AtomicError<Infallible> = AtomicError::ShortRead {
            path: PathBuf::from("/tmp/foo"),
            expected: 10,
        };

        // ACT
        let display = error.to_string();
        let source = error.source();

        // ASSERT
        assert_eq!(display, "short read writing /tmp/foo: expected 10 bytes");
        assert!(source.is_none());
    }

    #[test]
    fn unsupported_display_and_source() {
        // ARRANGE
        let error: AtomicError<Infallible> = AtomicError::Unsupported {
            path: PathBuf::from("/tmp/foo"),
            feature: "renameat2",
        };

        // ACT
        let display = error.to_string();
        let source = error.source();

        // ASSERT
        assert_eq!(display, "unsupported renameat2 at /tmp/foo");
        assert!(source.is_none());
    }

    #[test]
    fn io_display_and_source() {
        // ARRANGE
        let error: AtomicError<Infallible> = AtomicError::Io {
            path: PathBuf::from("/tmp/foo"),
            source: std::io::Error::other("boom"),
        };

        // ACT
        let display = error.to_string();
        let source = error.source().map(ToString::to_string);

        // ASSERT
        assert_eq!(display, "I/O error at /tmp/foo: boom");
        assert_eq!(source.as_deref(), Some("boom"));
    }
}
