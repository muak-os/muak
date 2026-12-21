//! Recursive flattened definition discovery and conflict tests.

pub mod common;

#[cfg(test)]
mod tests {
    use reconciled::discovery::load_definitions;
    use tempfile::TempDir;

    use crate::common::{DEVICE_DEFINITION, LINK_DEFINITION, write_definition_file};

    #[test]
    fn loads_nested_definitions_sorted_and_skips_non_toml() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("definitions");
        write_definition_file(&root, "zeta/nested/link.toml", LINK_DEFINITION);
        write_definition_file(&root, "alpha/device.toml", DEVICE_DEFINITION);
        write_definition_file(&root, "alpha/notes.txt", "not a definition");
        std::fs::create_dir_all(root.join("beta")).unwrap();

        // ACT
        let loaded = load_definitions(&root).unwrap();

        // ASSERT
        let kinds: Vec<&str> = loaded
            .registry
            .definitions()
            .iter()
            .map(|definition| definition.kind.as_str())
            .collect();
        assert_eq!(kinds, vec!["Device", "Link"]);
    }

    #[test]
    fn skips_symlinked_files_and_directories() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("definitions");
        let link_path = root.join("network/link.toml");
        write_definition_file(&root, "network/link.toml", LINK_DEFINITION);
        std::os::unix::fs::symlink(&link_path, root.join("network/alias.toml")).unwrap();
        std::os::unix::fs::symlink(root.join("network"), root.join("aliasdir")).unwrap();

        // ACT
        let loaded = load_definitions(&root).unwrap();

        // ASSERT
        assert_eq!(loaded.registry.len(), 1);
        assert_eq!(loaded.registry.definitions()[0].kind, "Link");
    }

    #[test]
    fn skips_non_regular_toml_entries() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("definitions");
        let socket_path = root.join("blocked.toml");
        std::fs::create_dir_all(&root).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(&socket_path).unwrap();
        write_definition_file(&root, "network/link.toml", LINK_DEFINITION);

        // ACT
        let loaded = load_definitions(&root).unwrap();
        drop(listener);

        // ASSERT
        assert_eq!(loaded.registry.len(), 1);
        assert_eq!(loaded.registry.definitions()[0].kind, "Link");
    }

    #[test]
    fn existing_empty_directory_yields_empty_registry() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("definitions");
        std::fs::create_dir_all(&root).unwrap();

        // ACT
        let loaded = load_definitions(&root).unwrap();

        // ASSERT
        assert!(loaded.registry.is_empty());
    }

    #[test]
    fn missing_root_reports_path_context() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("missing-definitions");

        // ACT
        let error = load_definitions(&root).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to read definitions directory"));
        assert!(rendered.contains(&root.display().to_string()));
    }

    #[test]
    fn root_that_is_a_file_reports_path_context() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("definitions");
        std::fs::write(&root, b"not a directory").unwrap();

        // ACT
        let error = load_definitions(&root).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to read definitions directory"));
        assert!(rendered.contains(&root.display().to_string()));
    }

    #[test]
    fn malformed_file_fails_with_path_context() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("definitions");
        let path = root.join("network/link.toml");
        write_definition_file(&root, "network/link.toml", "api_version = \n");

        // ACT
        let error = load_definitions(&root).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to parse definition file"));
        assert!(rendered.contains(&path.display().to_string()));
        assert!(rendered.contains("TOML parse error"));
    }

    #[test]
    fn old_definition_envelope_fails_with_path_context() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("definitions");
        let envelope = "api_version = \"muak.dev/v1\"\n\n[[definition]]\nkind = \"Link\"\n";
        let path = root.join("network/link.toml");
        write_definition_file(&root, "network/link.toml", envelope);

        // ACT
        let error = load_definitions(&root).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to parse definition file"));
        assert!(rendered.contains(&path.display().to_string()));
        assert!(rendered.contains("definition"));
    }

    #[test]
    fn duplicate_api_version_and_kind_conflict_reports_paths() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("definitions");
        let first = root.join("a/link.toml");
        write_definition_file(&root, "a/link.toml", LINK_DEFINITION);
        let second = root.join("b/link.toml");
        write_definition_file(&root, "b/link.toml", LINK_DEFINITION);

        // ACT
        let error = load_definitions(&root).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to build registry"));
        assert!(rendered.contains(&first.display().to_string()));
        assert!(rendered.contains(&second.display().to_string()));
        assert!(rendered.contains("duplicate definition network.muak.dev/v1alpha1/Link"));
    }

    #[test]
    fn duplicate_kind_across_api_versions_conflict_reports_paths() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("definitions");
        let first = root.join("a/link.toml");
        write_definition_file(&root, "a/link.toml", LINK_DEFINITION);
        let other_api = LINK_DEFINITION.replace("network.muak.dev/v1alpha1", "network.muak.dev/v2");
        let second = root.join("b/link.toml");
        write_definition_file(&root, "b/link.toml", &other_api);

        // ACT
        let error = load_definitions(&root).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to build registry"));
        assert!(rendered.contains(&first.display().to_string()));
        assert!(rendered.contains(&second.display().to_string()));
        assert!(rendered.contains("duplicate kind Link"));
    }

    #[test]
    fn alias_collision_conflict_reports_paths() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("definitions");
        let first = root.join("a/link.toml");
        write_definition_file(&root, "a/link.toml", LINK_DEFINITION);
        let clash = LINK_DEFINITION
            .replace("kind = \"Link\"", "kind = \"Port\"")
            .replace("plural = \"links\"", "plural = \"ports\"")
            .replace("singular = \"link\"", "singular = \"port\"");
        let second = root.join("b/port.toml");
        write_definition_file(&root, "b/port.toml", &clash);

        // ACT
        let error = load_definitions(&root).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to build registry"));
        assert!(rendered.contains(&first.display().to_string()));
        assert!(rendered.contains(&second.display().to_string()));
        assert!(rendered.contains("alias ln collision"));
    }
}
