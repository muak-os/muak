//! Integration tests for `AtomicSlot`.

mod common;

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use fs_atomic_linux::{AtomicError, AtomicSlot, Outcome};

    use crate::common::{FailingReader, Fixture, assert_entries};

    fn write(slot: &AtomicSlot<'_>, data: &[u8]) {
        let result = slot.write(|handle| handle.write_all(data));
        assert!(result.is_ok(), "write failed: {:?}", result.err());
    }

    #[test]
    fn first_write_creates_live_file_without_previous() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);

        // ACT
        write(&slot, b"ONE");

        // ASSERT
        assert_eq!(fixture.read("foo"), "ONE");
        assert!(!fixture.path("foo.old").exists());
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn second_write_keeps_previous_content() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);

        // ACT
        write(&slot, b"ONE");
        write(&slot, b"TWO");

        // ASSERT
        assert_eq!(fixture.read("foo"), "TWO");
        assert_eq!(fixture.read("foo.old"), "ONE");
        assert_entries(&fixture, &["foo", "foo.old"]);
    }

    #[test]
    fn third_write_replaces_previous_content() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);

        // ACT
        write(&slot, b"ONE");
        write(&slot, b"TWO");
        write(&slot, b"THREE");

        // ASSERT
        assert_eq!(fixture.read("foo"), "THREE");
        assert_eq!(fixture.read("foo.old"), "TWO");
        assert_entries(&fixture, &["foo", "foo.old"]);
    }

    #[test]
    fn restore_swaps_previous_back_and_consumes_old() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        write(&slot, b"ONE");
        write(&slot, b"TWO");

        // ACT
        let outcome = slot.restore_previous().expect("restore");

        // ASSERT
        assert_eq!(outcome, Outcome::Restored);
        assert_eq!(fixture.read("foo"), "ONE");
        assert!(!fixture.path("foo.old").exists());
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn restore_when_live_file_is_missing() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        write(&slot, b"ONE");
        write(&slot, b"TWO");
        std::fs::remove_file(fixture.path("foo")).expect("remove live file");

        // ACT
        let outcome = slot.restore_previous().expect("restore");

        // ASSERT
        assert_eq!(outcome, Outcome::Restored);
        assert_eq!(fixture.read("foo"), "ONE");
        assert!(!fixture.path("foo.old").exists());
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn restore_without_previous_returns_nothing() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        write(&slot, b"ONE");

        // ACT
        let outcome = slot.restore_previous().expect("restore");

        // ASSERT
        assert_eq!(outcome, Outcome::Nothing);
        assert_eq!(fixture.read("foo"), "ONE");
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn discard_removes_previous() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        write(&slot, b"ONE");
        write(&slot, b"TWO");

        // ACT
        let outcome = slot.discard_previous().expect("discard");

        // ASSERT
        assert_eq!(outcome, Outcome::Discarded);
        assert_eq!(fixture.read("foo"), "TWO");
        assert!(!fixture.path("foo.old").exists());
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn discard_removes_leftover_new() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        write(&slot, b"ONE");
        write(&slot, b"TWO");
        fixture.write("foo.new", b"PARTIAL");

        // ACT
        let outcome = slot.discard_previous().expect("discard");

        // ASSERT
        assert_eq!(outcome, Outcome::Discarded);
        assert_eq!(fixture.read("foo"), "TWO");
        assert!(!fixture.path("foo.old").exists());
        assert!(!fixture.path("foo.new").exists());
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn discard_without_previous_returns_nothing() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        write(&slot, b"ONE");

        // ACT
        let outcome = slot.discard_previous().expect("discard");

        // ASSERT
        assert_eq!(outcome, Outcome::Nothing);
        assert_eq!(fixture.read("foo"), "ONE");
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn recover_restores_live_from_previous() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        write(&slot, b"ONE");
        write(&slot, b"TWO");
        std::fs::remove_file(fixture.path("foo")).expect("remove live file");

        // ACT
        let outcome = slot.recover().expect("recover");

        // ASSERT
        assert_eq!(outcome, Outcome::Recovered);
        assert_eq!(fixture.read("foo"), "ONE");
        assert!(!fixture.path("foo.old").exists());
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn recover_removes_leftover_new_when_live_exists() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        write(&slot, b"ONE");
        fixture.write("foo.new", b"PARTIAL");

        // ACT
        let outcome = slot.recover().expect("recover");

        // ASSERT
        assert_eq!(outcome, Outcome::Discarded);
        assert_eq!(fixture.read("foo"), "ONE");
        assert!(!fixture.path("foo.new").exists());
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn recover_removes_lone_new_when_all_missing() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        fixture.write("foo.new", b"PARTIAL");

        // ACT
        let outcome = slot.recover().expect("recover");

        // ASSERT
        assert_eq!(outcome, Outcome::Discarded);
        assert!(!fixture.path("foo.new").exists());
        assert_entries(&fixture, &[]);
    }

    #[test]
    fn recover_without_old_or_new_returns_nothing() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        write(&slot, b"ONE");

        // ACT
        let outcome = slot.recover().expect("recover");

        // ASSERT
        assert_eq!(outcome, Outcome::Nothing);
        assert_eq!(fixture.read("foo"), "ONE");
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn stream_writes_and_keeps_previous_version() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        let mut first: &[u8] = b"ONE";
        let mut second: &[u8] = b"TWO";

        // ACT
        slot.write_stream(3, &mut first).expect("first stream");
        slot.write_stream(3, &mut second).expect("second stream");

        // ASSERT
        assert_eq!(fixture.read("foo"), "TWO");
        assert_eq!(fixture.read("foo.old"), "ONE");
        assert_entries(&fixture, &["foo", "foo.old"]);
    }

    #[test]
    fn failing_reader_keeps_live_and_previous() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        write(&slot, b"ONE");
        write(&slot, b"TWO");
        let mut reader = FailingReader;

        // ACT
        let result = slot.write_stream(10, &mut reader);

        // ASSERT
        match result {
            Err(AtomicError::Io { source, .. }) => {
                assert_eq!(source.kind(), std::io::ErrorKind::Other);
            }
            other => panic!("expected an IO error, got {other:?}"),
        }
        assert_eq!(fixture.read("foo"), "TWO");
        assert_eq!(fixture.read("foo.old"), "ONE");
        assert_entries(&fixture, &["foo", "foo.old"]);
    }

    #[test]
    fn short_stream_keeps_live_and_previous() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        write(&slot, b"ONE");
        write(&slot, b"TWO");
        let mut reader: &[u8] = b"abc";

        // ACT
        let result = slot.write_stream(10, &mut reader);

        // ASSERT
        assert!(matches!(
            result,
            Err(AtomicError::ShortRead { expected: 10, .. })
        ));
        assert_eq!(fixture.read("foo"), "TWO");
        assert_eq!(fixture.read("foo.old"), "ONE");
        assert!(!fixture.path("foo.new").exists());
        assert_entries(&fixture, &["foo", "foo.old"]);
    }

    #[test]
    fn previous_path_returns_old_sibling() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);

        // ACT
        let previous = slot.previous_path();

        // ASSERT
        assert_eq!(previous, fixture.path("foo.old"));
    }

    #[test]
    fn mode_preserved() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        write(&slot, b"ONE");
        fixture.set_mode("foo", 0o640);

        // ACT
        write(&slot, b"TWO");

        // ASSERT
        assert_eq!(fixture.mode("foo"), 0o640);
    }

    #[test]
    fn explicit_mode_applied_to_new_file() {
        // ARRANGE
        let fixture = Fixture::new();
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path).mode(0o600);

        // ACT
        write(&slot, b"ONE");

        // ASSERT
        assert_eq!(fixture.mode("foo"), 0o600);
        assert_entries(&fixture, &["foo"]);
    }

    #[test]
    fn write_does_not_follow_new_symlink() {
        // ARRANGE
        let fixture = Fixture::new();
        let outside = tempfile::tempdir().expect("outside dir");
        let target = outside.path().join("target");
        let path = fixture.path("foo");
        let slot = AtomicSlot::new(&path);
        std::os::unix::fs::symlink(&target, fixture.path("foo.new")).expect("create symlink");

        // ACT
        write(&slot, b"ONE");

        // ASSERT
        std::fs::symlink_metadata(&target).expect_err("outside target must not exist");
        assert_eq!(fixture.read("foo"), "ONE");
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
        let slot = AtomicSlot::new(path);

        // ACT
        write(&slot, b"ONE");

        // ASSERT
        assert_eq!(fixture.read("literal"), "ONE");
        assert_entries(&fixture, &["literal"]);
    }
}
