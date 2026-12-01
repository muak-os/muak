//! Integration tests for `AtomicFile`.

mod common;

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use fs_atomic_linux::{AllowOverwrite, AtomicError, AtomicFile, DisallowOverwrite};

    use crate::common::{FailingReader, Fixture, assert_entries};

    #[test]
    fn allow_replaces_content_and_leaves_no_temp() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.write("foo", b"OLD");
        let path = fixture.path("foo");
        let file = AtomicFile::new(&path, AllowOverwrite);

        // ACT
        file.write(|handle| handle.write_all(b"NEW"))
            .expect("write");

        // ASSERT
        assert_eq!(fixture.read("foo"), "NEW");
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn allow_creates_a_new_file() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let file = AtomicFile::new(&path, AllowOverwrite);

        // ACT
        file.write(|handle| handle.write_all(b"NEW"))
            .expect("write");

        // ASSERT
        assert_eq!(fixture.read("foo"), "NEW");
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn disallow_refuses_existing_destination() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.write("foo", b"OLD");
        let path = fixture.path("foo");
        let file = AtomicFile::new(&path, DisallowOverwrite);

        // ACT
        let result = file.write(|handle| handle.write_all(b"NEW"));

        // ASSERT
        match result {
            Err(AtomicError::Io { path, source }) => {
                assert_eq!(path, fixture.path("foo"));
                assert_eq!(source.kind(), std::io::ErrorKind::AlreadyExists);
            }
            other => panic!("expected an IO error, got {other:?}"),
        }
        assert_eq!(fixture.read("foo"), "OLD");
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn disallow_creates_when_destination_is_missing() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let file = AtomicFile::new(&path, DisallowOverwrite);

        // ACT
        file.write(|handle| handle.write_all(b"NEW"))
            .expect("write");

        // ASSERT
        assert_eq!(fixture.read("foo"), "NEW");
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn callback_error_keeps_destination_and_removes_temp() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.write("foo", b"OLD");
        let path = fixture.path("foo");
        let file = AtomicFile::new(&path, AllowOverwrite);

        // ACT
        let result: Result<(), AtomicError<&str>> = file.write(|handle| {
            handle.write_all(b"PARTIAL").expect("write partial");
            Err("boom")
        });

        // ASSERT
        assert!(matches!(result, Err(AtomicError::User("boom"))));
        assert_eq!(fixture.read("foo"), "OLD");
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn short_stream_keeps_destination_and_removes_temp() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.write("foo", b"OLD");
        let path = fixture.path("foo");
        let file = AtomicFile::new(&path, AllowOverwrite);
        let mut reader: &[u8] = b"abc";

        // ACT
        let result = file.write_stream(10, &mut reader);

        // ASSERT
        assert!(matches!(
            result,
            Err(AtomicError::ShortRead { expected: 10, .. })
        ));
        assert_eq!(fixture.read("foo"), "OLD");
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn failing_reader_keeps_destination_and_removes_temp() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.write("foo", b"OLD");
        let path = fixture.path("foo");
        let file = AtomicFile::new(&path, AllowOverwrite);
        let mut reader = FailingReader;

        // ACT
        let result = file.write_stream(10, &mut reader);

        // ASSERT
        match result {
            Err(AtomicError::Io { source, .. }) => {
                assert_eq!(source.kind(), std::io::ErrorKind::Other);
            }
            other => panic!("expected an IO error, got {other:?}"),
        }
        assert_eq!(fixture.read("foo"), "OLD");
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn stream_writes_exact_content() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let file = AtomicFile::new(&path, DisallowOverwrite);
        let mut reader: &[u8] = b"HELLO";

        // ACT
        file.write_stream(5, &mut reader).expect("stream");

        // ASSERT
        assert_eq!(fixture.read("foo"), "HELLO");
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn mode_preserved_from_existing_destination() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.write("foo", b"OLD");
        fixture.set_mode("foo", 0o640);
        let path = fixture.path("foo");
        let file = AtomicFile::new(&path, AllowOverwrite);

        // ACT
        file.write(|handle| handle.write_all(b"NEW"))
            .expect("write");

        // ASSERT
        assert_eq!(fixture.mode("foo"), 0o640);
    }

    #[test]
    fn explicit_mode_applied_to_new_file() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let file = AtomicFile::new(&path, DisallowOverwrite).mode(0o600);

        // ACT
        file.write(|handle| handle.write_all(b"NEW"))
            .expect("write");

        // ASSERT
        assert_eq!(fixture.mode("foo"), 0o600);
    }

    #[test]
    fn missing_parent_fails_without_side_effects() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("missing/foo");
        let file = AtomicFile::new(&path, AllowOverwrite);

        // ACT
        let result = file.write(|handle| handle.write_all(b"NEW"));

        // ASSERT
        assert!(matches!(result, Err(AtomicError::Io { .. })));
        assert_entries(&fixture, &[]);
    }

    #[test]
    fn destination_directory_fails_without_side_effects() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        std::fs::create_dir_all(&path).expect("create dir");
        let file = AtomicFile::new(&path, AllowOverwrite);

        // ACT
        let result = file.write(|handle| handle.write_all(b"NEW"));

        // ASSERT
        assert!(matches!(result, Err(AtomicError::Io { .. })));
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn str_path_compiles_and_works() {
        // ARRANGE
        let fixture = Fixture::new();
        let owned = fixture
            .path("literal")
            .to_str()
            .expect("utf8 path")
            .to_owned();
        let path: &str = &owned;
        let file = AtomicFile::new(path, DisallowOverwrite);

        // ACT
        file.write(|handle| handle.write_all(b"NEW"))
            .expect("write");

        // ASSERT
        assert_eq!(fixture.read("literal"), "NEW");
        assert_entries(&fixture, &["literal"]);
    }
}
