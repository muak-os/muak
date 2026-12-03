//! Atomic writes for cache entries.

use std::io::Write as _;
use std::path::Path;

use fs_atomic_linux::{AllowOverwrite, AtomicFile};

/// Write `data` to `path` atomically, so a crash never leaves a partial file.
pub(crate) fn atomic(path: &Path, data: &[u8]) {
    let Some(parent) = path.parent() else {
        return;
    };
    if let Err(error) = std::fs::create_dir_all(parent) {
        let _reported = writeln!(
            std::io::stderr(),
            "Failed to create {}: {error}",
            parent.display()
        );
        return;
    }
    if let Err(error) = AtomicFile::new(path, AllowOverwrite).write(|file| file.write_all(data)) {
        let _reported = writeln!(
            std::io::stderr(),
            "Failed to write {}: {error}",
            path.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::atomic;

    #[test]
    fn atomic_write_leaves_only_the_target() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let path = tmp.path().join("test-file");

        // ACT
        atomic(&path, b"hello");

        // ASSERT
        assert!(path.exists());
        let names: Vec<String> = tmp
            .path()
            .read_dir()
            .expect("read dir")
            .map(|entry| {
                entry
                    .expect("dir entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, vec!["test-file".to_owned()]);
    }

    #[test]
    fn atomic_write_reports_parent_creation_failure() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let parent = tmp.path().join("parent-file");
        std::fs::write(&parent, b"not a directory").expect("write parent file");
        let path = parent.join("child");

        // ACT
        atomic(&path, b"hello");

        // ASSERT
        let parent_contents = std::fs::read(&parent).expect("read parent file");
        assert_eq!(parent_contents, b"not a directory");
        assert!(!path.exists(), "the child must not be created");
    }

    #[test]
    fn atomic_write_reports_destination_failure() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let path = tmp.path().join("destination-dir");
        std::fs::create_dir_all(&path).expect("create destination dir");

        // ACT
        atomic(&path, b"hello");

        // ASSERT
        assert!(
            std::fs::metadata(&path).expect("destination meta").is_dir(),
            "the destination must stay a directory"
        );
        let names: Vec<String> = tmp
            .path()
            .read_dir()
            .expect("read dir")
            .map(|entry| {
                entry
                    .expect("dir entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, vec!["destination-dir".to_owned()]);
    }
}
