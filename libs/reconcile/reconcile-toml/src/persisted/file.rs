//! Snapshot file loading and atomic writing.

use std::io::Write as _;
use std::path::Path;

use fs_atomic_linux::{AllowOverwrite, AtomicFile};
use serde_json::Value;

use crate::failure::CodecError;
use crate::persisted::{encode_snapshot_value, parse_snapshot_value};

pub(super) fn load_snapshot(path: &Path) -> Result<Option<Value>, CodecError> {
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(CodecError::new(
                path.display().to_string(),
                format!("failed to read snapshot: {error}"),
            ));
        }
    };

    if source.trim().is_empty() {
        return Err(CodecError::new(
            path.display().to_string(),
            "snapshot document is empty",
        ));
    }

    parse_snapshot_value(&source)
        .map(Some)
        .map_err(|error| error.in_file(path))
}

pub(super) fn write_snapshot_atomic(path: &Path, snapshot: &Value) -> Result<(), CodecError> {
    let encoded = encode_snapshot_value(snapshot).map_err(|error| error.in_file(path))?;
    if path.file_name().is_none() {
        return Err(CodecError::new(
            path.display().to_string(),
            "snapshot path must include a file name",
        ));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|error| {
            CodecError::new(
                parent.display().to_string(),
                format!("failed to create snapshot directory: {error}"),
            )
        })?;
    }
    AtomicFile::new(path, AllowOverwrite)
        .write(|file| file.write_all(encoded.as_bytes()))
        .map_err(|error| {
            CodecError::new(
                path.display().to_string(),
                format!("failed to write snapshot: {error}"),
            )
        })
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use crate::persisted::{
        encode_snapshot_value, load_snapshot, parse_snapshot_value, write_snapshot_atomic,
    };

    const SNAPSHOT: &str = r#"
api_version = "reconcile.dev/v1"
resource_version = 1
next_uid = 2

[[resource]]
api_version = "network.reconcile.dev/v1alpha1"
kind = "Link"
name = "one"
uid = 1
generation = 1
resource_version = 1
observed_generation = 0
finalizers = []
created_at = 10
updated_at = 10

[resource.spec]
type = "dummy"
"#;

    fn snapshot_value() -> Value {
        parse_snapshot_value(SNAPSHOT).unwrap()
    }

    fn dir_entries(dir: &std::path::Path) -> Vec<String> {
        let mut entries = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect::<Vec<String>>();
        entries.sort();

        entries
    }

    #[test]
    fn missing_snapshot_file_loads_as_none() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.toml");

        // ACT
        let loaded = load_snapshot(&path).unwrap();

        // ASSERT
        assert!(loaded.is_none());
        assert!(!path.exists());
    }

    #[test]
    fn loads_existing_snapshot_and_reports_malformed_file_context() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("good.toml");
        let bad = dir.path().join("bad.toml");
        std::fs::write(&good, SNAPSHOT).unwrap();
        std::fs::write(&bad, "api_version = \n").unwrap();

        // ACT
        let loaded = load_snapshot(&good).unwrap().unwrap();
        let error = load_snapshot(&bad).unwrap_err();

        // ASSERT
        assert_eq!(loaded, snapshot_value());
        assert!(error.context.contains("bad.toml"));
        assert_ne!(error.message, "");
    }

    #[test]
    fn writes_atomically_and_replaces_existing_without_temp_entries() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.toml");
        let first = snapshot_value();
        let mut second_object = first.as_object().unwrap().clone();
        second_object.insert(String::from("resource_version"), Value::from(9_i64));
        let second = Value::Object(second_object);

        // ACT
        write_snapshot_atomic(&path, &first).unwrap();
        let first_disk = std::fs::read_to_string(&path).unwrap();
        let entries_after_first = dir_entries(dir.path());
        let loaded_first = load_snapshot(&path).unwrap().unwrap();
        write_snapshot_atomic(&path, &second).unwrap();
        let entries_after_second = dir_entries(dir.path());
        let loaded_second = load_snapshot(&path).unwrap().unwrap();

        // ASSERT
        assert_eq!(first_disk, encode_snapshot_value(&first).unwrap());
        assert_eq!(entries_after_first, vec![String::from("store.toml")]);
        assert_eq!(entries_after_second, vec![String::from("store.toml")]);
        assert_eq!(loaded_first, first);
        assert_eq!(loaded_second, second);
        assert_eq!(
            loaded_second
                .get("resource_version")
                .and_then(Value::as_i64),
            Some(9)
        );
    }

    #[test]
    fn creates_missing_parent_directory() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state/store.toml");
        let snapshot = snapshot_value();

        // ACT
        write_snapshot_atomic(&path, &snapshot).unwrap();
        let loaded = load_snapshot(&path).unwrap().unwrap();
        let entries = dir_entries(&dir.path().join("state"));

        // ASSERT
        assert_eq!(loaded, snapshot);
        assert_eq!(entries, vec![String::from("store.toml")]);
    }

    #[test]
    fn non_representable_snapshot_write_leaves_existing_file_untouched() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.toml");
        let original = snapshot_value();
        write_snapshot_atomic(&path, &original).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        // ACT
        let error = write_snapshot_atomic(&path, &Value::Null).unwrap_err();
        let after = std::fs::read_to_string(&path).unwrap();
        let entries = dir_entries(dir.path());

        // ASSERT
        assert!(error.context.contains("store.toml"));
        assert_eq!(before, after);
        assert_eq!(entries, vec![String::from("store.toml")]);
    }

    #[test]
    fn empty_snapshot_file_is_rejected() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.toml");
        std::fs::write(&path, "").unwrap();

        // ACT
        let error = load_snapshot(&path).unwrap_err();

        // ASSERT
        assert!(error.context.contains("store.toml"));
        assert!(error.message.contains("empty"));
    }

    #[test]
    fn rejects_path_without_file_name() {
        // ARRANGE
        let path = std::path::Path::new("/");

        // ACT
        let error = write_snapshot_atomic(path, &snapshot_value()).unwrap_err();

        // ASSERT
        assert!(error.message.contains("file name"));
    }

    #[test]
    fn load_reports_non_not_found_io_error_with_path_context() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snapshot-dir");
        std::fs::create_dir_all(&path).unwrap();

        // ACT
        let error = load_snapshot(&path).unwrap_err();

        // ASSERT
        assert!(error.context.contains("snapshot-dir"));
        assert!(error.message.contains("failed to read snapshot"));
    }

    #[test]
    fn destination_directory_failure_leaves_no_temp_file() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.toml");
        std::fs::create_dir_all(&path).unwrap();

        // ACT
        let error = write_snapshot_atomic(&path, &snapshot_value()).unwrap_err();
        let entries = dir_entries(dir.path());

        // ASSERT
        assert!(error.context.contains("store.toml"));
        assert!(error.message.contains("failed to write snapshot"));
        assert!(path.is_dir());
        assert_eq!(entries, vec![String::from("store.toml")]);
    }
}
