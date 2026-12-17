//! Socket preparation tests.

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    use reconciled::prepare_socket;
    use tempfile::TempDir;

    #[test]
    fn creates_missing_parent_with_private_permissions() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("run");
        let socket = root.join("reconciled.sock");

        // ACT
        prepare_socket(&socket).unwrap();

        // ASSERT
        assert!(!socket.exists());
        assert_eq!(mode_of(&root), 0o700);
    }

    #[test]
    fn removes_stale_file_and_keeps_private_parent_permissions() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("run");
        fs::create_dir_all(&root).unwrap();
        let socket = root.join("reconciled.sock");
        fs::write(&socket, b"stale").unwrap();

        // ACT
        prepare_socket(&socket).unwrap();

        // ASSERT
        assert!(!socket.exists());
        assert_eq!(mode_of(&root), 0o700);
    }

    fn mode_of(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }
}
