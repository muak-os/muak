//! Extension discovery, validation, and ownership tests.

pub mod common;

#[cfg(test)]
mod tests {
    use reconciled::discovery::load_extensions;
    use tempfile::TempDir;

    use crate::common::{
        DEVICE_ENTRY, LINK_ENTRY, definition_file, extension_metadata, extension_metadata_roles,
        write_extension,
    };

    #[test]
    fn loads_extensions_in_lexicographic_order_and_skips_non_directories() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("extensions");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("reconciled.sock"), b"stale").unwrap();
        let device = definition_file(&[DEVICE_ENTRY]);
        let link = definition_file(&[LINK_ENTRY]);
        write_extension(
            &root,
            "zeta",
            &link,
            &extension_metadata("zeta", &["network.muak.dev/v1alpha1/Link"]),
        );
        write_extension(
            &root,
            "alpha",
            &device,
            &extension_metadata("alpha", &["fabric.muak.dev/v1alpha1/Device"]),
        );

        // ACT
        let loaded = load_extensions(&root).unwrap();

        // ASSERT
        let kinds: Vec<&str> = loaded
            .registry
            .definitions()
            .iter()
            .map(|definition| definition.kind.as_str())
            .collect();
        assert_eq!(kinds, vec!["Device", "Link"]);
        let names: Vec<&str> = loaded
            .metadata
            .iter()
            .map(|metadata| metadata.name.as_str())
            .collect();
        assert_eq!(names, vec!["alpha", "zeta"]);
    }

    #[test]
    fn skips_symlinked_directories() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("extensions");
        write_extension(
            &root,
            "network",
            &definition_file(&[LINK_ENTRY]),
            &extension_metadata("network", &["network.muak.dev/v1alpha1/Link"]),
        );
        std::os::unix::fs::symlink(root.join("network"), root.join("alias")).unwrap();

        // ACT
        let loaded = load_extensions(&root).unwrap();

        // ASSERT
        assert_eq!(loaded.metadata.len(), 1);
        assert_eq!(loaded.metadata[0].name, "network");
        assert_eq!(loaded.registry.len(), 1);
    }

    #[test]
    fn missing_extensions_root_reports_path_context() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("missing-extensions");

        // ACT
        let error = load_extensions(&root).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to read extensions directory"));
        assert!(rendered.contains(&root.display().to_string()));
    }

    #[test]
    fn loads_multiple_definitions_from_one_extension() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("extensions");
        let definition = definition_file(&[LINK_ENTRY, DEVICE_ENTRY]);
        let kinds = [
            "network.muak.dev/v1alpha1/Link",
            "fabric.muak.dev/v1alpha1/Device",
        ];
        write_extension(
            &root,
            "platform",
            &definition,
            &extension_metadata("platform", &kinds),
        );

        // ACT
        let loaded = load_extensions(&root).unwrap();

        // ASSERT
        assert_eq!(loaded.registry.len(), 2);
        assert_eq!(loaded.metadata.len(), 1);
        assert_eq!(loaded.metadata[0].name, "platform");
        assert_eq!(loaded.registry.definitions()[0].kind, "Link");
        assert_eq!(loaded.registry.definitions()[1].kind, "Device");
    }

    #[test]
    fn missing_definition_or_metadata_file_reports_path_context() {
        // ARRANGE
        let missing_definition = TempDir::new().unwrap();
        let root = missing_definition.path().join("extensions");
        write_extension(&root, "network", "", &extension_metadata("network", &[]));
        std::fs::remove_file(root.join("network").join("definition.toml")).unwrap();
        let missing_metadata = TempDir::new().unwrap();
        let root_two = missing_metadata.path().join("extensions");
        write_extension(&root_two, "network", &definition_file(&[LINK_ENTRY]), "");
        std::fs::remove_file(root_two.join("network").join("extension.toml")).unwrap();

        // ACT
        let definition_error = load_extensions(&root).unwrap_err();
        let metadata_error = load_extensions(&root_two).unwrap_err();

        // ASSERT
        let definition_rendered = format!("{definition_error:#}");
        assert!(definition_rendered.contains("definition.toml"));
        assert!(definition_rendered.contains("failed to read"));
        let metadata_rendered = format!("{metadata_error:#}");
        assert!(metadata_rendered.contains("extension.toml"));
        assert!(metadata_rendered.contains("failed to read"));
    }

    #[test]
    fn malformed_definition_and_metadata_fail_with_path_context() {
        // ARRANGE
        let bad_definition = TempDir::new().unwrap();
        let root = bad_definition.path().join("extensions");
        write_extension(
            &root,
            "network",
            "api_version = \n",
            &extension_metadata("network", &[]),
        );
        let bad_metadata = TempDir::new().unwrap();
        let root_two = bad_metadata.path().join("extensions");
        write_extension(
            &root_two,
            "network",
            &definition_file(&[LINK_ENTRY]),
            "api_version = \n",
        );

        // ACT
        let definition_error = load_extensions(&root).unwrap_err();
        let metadata_error = load_extensions(&root_two).unwrap_err();

        // ASSERT
        assert!(
            format!("{definition_error:#}").contains(&root.join("network").display().to_string())
        );
        assert!(
            format!("{metadata_error:#}").contains(&root_two.join("network").display().to_string())
        );
    }

    #[test]
    fn duplicate_definitions_in_one_extension_conflict() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("extensions");
        let definition = definition_file(&[LINK_ENTRY, LINK_ENTRY]);
        write_extension(
            &root,
            "network",
            &definition,
            &extension_metadata("network", &["network.muak.dev/v1alpha1/Link"]),
        );

        // ACT
        let error = load_extensions(&root).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to build registry"));
        assert!(rendered.contains("network.muak.dev/v1alpha1/Link"));
    }

    #[test]
    fn metadata_name_must_match_directory_name() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("extensions");
        write_extension(
            &root,
            "network",
            &definition_file(&[LINK_ENTRY]),
            &extension_metadata("other", &["network.muak.dev/v1alpha1/Link"]),
        );

        // ACT
        let error = load_extensions(&root).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("does not match directory name"));
        assert!(rendered.contains("`other`"));
        assert!(rendered.contains("`network`"));
    }

    #[test]
    fn metadata_bindings_must_cover_definitions() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("extensions");
        write_extension(
            &root,
            "network",
            &definition_file(&[LINK_ENTRY]),
            &extension_metadata_roles("network", &["network.muak.dev/v1alpha1/Link"], &[]),
        );

        // ACT
        let error = load_extensions(&root).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("invalid kind bindings"));
        assert!(rendered.contains("executor.kinds"));
        assert!(rendered.contains("network.muak.dev/v1alpha1/Link"));
    }

    #[test]
    fn cross_extension_controller_ownership_conflict_fails() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let root = directory.path().join("extensions");
        let definition = definition_file(&[LINK_ENTRY]);
        let kinds = ["network.muak.dev/v1alpha1/Link"];
        write_extension(
            &root,
            "alpha",
            &definition,
            &extension_metadata("alpha", &kinds),
        );
        write_extension(
            &root,
            "beta",
            &definition,
            &extension_metadata("beta", &kinds),
        );

        // ACT
        let error = load_extensions(&root).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("controller ownership conflict"));
        assert!(rendered.contains("network.muak.dev/v1alpha1/Link"));
        assert!(rendered.contains("`alpha`"));
        assert!(rendered.contains("`beta`"));
    }
}
