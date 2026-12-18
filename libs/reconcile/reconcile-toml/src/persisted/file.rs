//! Snapshot file loading and atomic writing.

use std::path::{Path, PathBuf};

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
    let temp_path = temp_path(path)?;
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
    if let Err(error) = std::fs::write(&temp_path, encoded.as_bytes()) {
        let _cleanup = std::fs::remove_file(&temp_path);
        return Err(CodecError::new(
            temp_path.display().to_string(),
            format!("failed to write temporary snapshot: {error}"),
        ));
    }
    if let Err(error) = std::fs::rename(&temp_path, path) {
        let _cleanup = std::fs::remove_file(&temp_path);
        return Err(CodecError::new(
            path.display().to_string(),
            format!(
                "failed to replace snapshot `{}` from `{}`: {error}",
                path.display(),
                temp_path.display()
            ),
        ));
    }

    Ok(())
}

fn temp_path(path: &Path) -> Result<PathBuf, CodecError> {
    let Some(file_name) = path.file_name() else {
        return Err(CodecError::new(
            path.display().to_string(),
            "snapshot path must include a file name",
        ));
    };
    let mut temp_name = file_name.to_os_string();
    temp_name.push(".tmp");

    Ok(path.with_file_name(temp_name))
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

    #[test]
    fn missing_snapshot_file_loads_as_none() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resources.toml");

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
    fn writes_atomically_through_sibling_temp_and_replaces_existing() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resources.toml");
        let first = snapshot_value();
        let mut second_object = first.as_object().unwrap().clone();
        second_object.insert(String::from("resource_version"), Value::from(9_i64));
        let second = Value::Object(second_object);

        // ACT
        write_snapshot_atomic(&path, &first).unwrap();
        let first_disk = std::fs::read_to_string(&path).unwrap();
        let first_temp = dir.path().join("resources.toml.tmp");
        let temp_after_first = first_temp.exists();
        let loaded_first = load_snapshot(&path).unwrap().unwrap();
        write_snapshot_atomic(&path, &second).unwrap();
        let loaded_second = load_snapshot(&path).unwrap().unwrap();

        // ASSERT
        assert_eq!(first_disk, encode_snapshot_value(&first).unwrap());
        assert!(!temp_after_first);
        assert_eq!(loaded_first, first);
        assert_eq!(loaded_second, second);
        assert_eq!(
            loaded_second
                .get("resource_version")
                .and_then(Value::as_i64),
            Some(9)
        );
        assert!(!first_temp.exists());
    }

    #[test]
    fn creates_missing_parent_directory() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state/resources.toml");
        let snapshot = snapshot_value();

        // ACT
        write_snapshot_atomic(&path, &snapshot).unwrap();
        let loaded = load_snapshot(&path).unwrap().unwrap();

        // ASSERT
        assert_eq!(loaded, snapshot);
        assert!(!dir.path().join("state/resources.toml.tmp").exists());
    }

    #[test]
    fn non_representable_snapshot_write_leaves_existing_file_untouched() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resources.toml");
        let original = snapshot_value();
        write_snapshot_atomic(&path, &original).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        // ACT
        let error = write_snapshot_atomic(&path, &Value::Null).unwrap_err();
        let after = std::fs::read_to_string(&path).unwrap();

        // ASSERT
        assert!(error.context.contains("resources.toml"));
        assert_eq!(before, after);
        assert!(!dir.path().join("resources.toml.tmp").exists());
    }

    #[test]
    fn empty_snapshot_file_is_rejected() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resources.toml");
        std::fs::write(&path, "").unwrap();

        // ACT
        let error = load_snapshot(&path).unwrap_err();

        // ASSERT
        assert!(error.context.contains("resources.toml"));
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
    fn write_failure_cleans_temp_and_preserves_existing_snapshot() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resources.toml");
        let original = snapshot_value();
        write_snapshot_atomic(&path, &original).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();
        let temp_path = dir.path().join("resources.toml.tmp");
        std::fs::create_dir_all(&temp_path).unwrap();

        // ACT
        let error = write_snapshot_atomic(&path, &original).unwrap_err();
        let after = std::fs::read_to_string(&path).unwrap();

        // ASSERT
        assert!(error.context.contains("resources.toml.tmp"));
        assert!(error.message.contains("failed to write temporary snapshot"));
        assert_eq!(before, after);
        assert!(temp_path.is_dir());
    }

    #[test]
    fn rename_failure_removes_temporary_file() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resources.toml");
        std::fs::create_dir_all(&path).unwrap();
        let temp_path = dir.path().join("resources.toml.tmp");

        // ACT
        let error = write_snapshot_atomic(&path, &snapshot_value()).unwrap_err();

        // ASSERT
        assert!(error.context.contains("resources.toml"));
        assert!(error.message.contains("failed to replace snapshot"));
        assert!(!temp_path.exists());
        assert!(path.is_dir());
    }
}
