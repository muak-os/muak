//! Socket directory preparation tests.

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use reconciled::prepare_socket;
    use tempfile::TempDir;

    #[test]
    fn preserves_existing_parent_mode_and_removes_stale_file() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let parent = directory.path().join("run");
        std::fs::create_dir_all(&parent).unwrap();
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o755)).unwrap();
        let socket = parent.join("reconciled.sock");
        std::fs::write(&socket, b"stale").unwrap();

        // ACT
        prepare_socket(&socket).unwrap();

        // ASSERT
        assert!(!socket.exists());
        let mode = std::fs::metadata(&parent).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
    }

    #[test]
    fn missing_socket_and_nested_parent_are_created() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let socket = directory.path().join("nested/run/reconciled.sock");

        // ACT
        prepare_socket(&socket).unwrap();

        // ASSERT
        assert!(!socket.exists());
        let parent = socket.parent().unwrap();
        let mode = std::fs::metadata(parent).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    #[test]
    fn parent_that_is_a_file_is_reported_as_error() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let parent = directory.path().join("run");
        std::fs::write(&parent, b"not a directory").unwrap();
        let socket = parent.join("reconciled.sock");

        // ACT
        let error = prepare_socket(&socket).unwrap_err();

        // ASSERT
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    }
}
