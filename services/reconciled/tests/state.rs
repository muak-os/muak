//! Persisted state loading, preservation, and API persistence tests.

pub mod common;

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use reconcile_api::error::ApiError;
    use reconcile_api::types::{ListQuery, Precondition};
    use reconciled::{TomlPersistence, build_api};
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use crate::common::{
        LINK_API, SNAPSHOT, TOML_CONTENT_TYPE, UNKNOWN_SNAPSHOT, apply_body, finalizers_body,
        link_config, link_document, status_body,
    };

    #[test]
    fn missing_snapshot_starts_with_empty_store() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let config = link_config(&directory);

        // ACT
        let api = build_api(&config).unwrap();
        let listed = api.list(LINK_API, "links", ListQuery::default()).unwrap();

        // ASSERT
        assert_eq!(listed, json!({"items": [], "resource_version": 0_u64}));
        assert!(!config.store_path.exists());
    }

    #[test]
    fn valid_snapshot_restores_known_resource() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let config = link_config(&directory);
        std::fs::create_dir_all(config.store_path.parent().unwrap()).unwrap();
        std::fs::write(&config.store_path, SNAPSHOT).unwrap();

        // ACT
        let api = build_api(&config).unwrap();
        let resource = api.get(LINK_API, "links", "muak-dummy0", false).unwrap();

        // ASSERT
        assert_eq!(resource["uid"], json!(1_u64));
        assert_eq!(resource["generation"], json!(1_u64));
        assert_eq!(resource["resource_version"], json!(3_u64));
        assert_eq!(resource["observed_generation"], json!(1_u64));
        assert_eq!(resource["spec"]["up"], json!(true));
        assert_eq!(resource["spec"]["mtu"], json!(1500_u64));
        assert_eq!(resource["status"]["ready"], json!(true));
    }

    #[test]
    fn unregistered_snapshot_entries_are_preserved_on_save() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let config = link_config(&directory);
        std::fs::create_dir_all(config.store_path.parent().unwrap()).unwrap();
        std::fs::write(&config.store_path, UNKNOWN_SNAPSHOT).unwrap();
        let api = build_api(&config).unwrap();

        // ACT
        api.apply(
            Some(TOML_CONTENT_TYPE),
            &apply_body(&[link_document("link1")]),
        )
        .unwrap();
        let saved = reconcile_toml::persisted::load_snapshot(&config.store_path)
            .unwrap()
            .unwrap();

        // ASSERT
        let resources = saved["resource"].as_array().unwrap();
        let widget = resources
            .iter()
            .find(|entry| entry["kind"] == json!("Widget"))
            .unwrap();
        assert_eq!(widget["name"], json!("one"));
        assert_eq!(widget["spec"], json!({"size": 4_u64}));
        assert_eq!(widget["uid"], json!(2_u64));
        assert_eq!(resources.len(), 3);
    }

    #[test]
    fn zero_byte_snapshot_file_aborts_with_path_context() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let config = link_config(&directory);
        std::fs::create_dir_all(config.store_path.parent().unwrap()).unwrap();
        std::fs::write(&config.store_path, b"").unwrap();

        // ACT
        let error = build_api(&config)
            .err()
            .expect("zero-byte snapshot must be rejected");
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to load resource snapshot"));
        assert!(rendered.contains(&config.store_path.display().to_string()));
    }

    #[test]
    fn malformed_or_invalid_snapshot_aborts_with_path_context() {
        // ARRANGE
        let malformed = TempDir::new().unwrap();
        let malformed_config = link_config(&malformed);
        std::fs::create_dir_all(malformed_config.store_path.parent().unwrap()).unwrap();
        std::fs::write(&malformed_config.store_path, "api_version = \n").unwrap();
        let invalid = TempDir::new().unwrap();
        let invalid_config = link_config(&invalid);
        std::fs::create_dir_all(invalid_config.store_path.parent().unwrap()).unwrap();
        let invalid_source = SNAPSHOT.replace("type = \"dummy\"", "type = \"invalid\"");
        std::fs::write(&invalid_config.store_path, invalid_source).unwrap();

        // ACT
        let malformed_error = build_api(&malformed_config)
            .err()
            .expect("malformed snapshot must be rejected");
        let invalid_error = build_api(&invalid_config)
            .err()
            .expect("invalid snapshot must be rejected");

        // ASSERT
        let malformed_rendered = format!("{malformed_error:#}");
        assert!(malformed_rendered.contains("failed to load resource snapshot"));
        assert!(malformed_rendered.contains(&malformed_config.store_path.display().to_string()));
        let invalid_rendered = format!("{invalid_error:#}");
        assert!(invalid_rendered.contains("failed to restore resource snapshot"));
        assert!(invalid_rendered.contains(&invalid_config.store_path.display().to_string()));
    }

    #[test]
    fn api_mutations_persist_and_reload_restores_state() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let config = link_config(&directory);
        let api = build_api(&config).unwrap();

        // ACT
        let applied = api
            .apply(
                Some(TOML_CONTENT_TYPE),
                &apply_body(&[link_document("link0")]),
            )
            .unwrap();
        let entries_after_apply = dir_entries(config.store_path.parent().unwrap());
        let after_apply = reconcile_toml::persisted::load_snapshot(&config.store_path)
            .unwrap()
            .unwrap();
        let status = api
            .update_status(
                LINK_API,
                "links",
                "link0",
                Precondition::default(),
                &status_body(1, &json!({"ready": true, "exists": true})),
            )
            .unwrap();
        let after_status = reconcile_toml::persisted::load_snapshot(&config.store_path)
            .unwrap()
            .unwrap();
        let reloaded = build_api(&config).unwrap();
        let restored = reloaded.get(LINK_API, "links", "link0", false).unwrap();
        reloaded
            .delete(LINK_API, "links", "link0", Precondition::default())
            .unwrap();
        let after_delete = reconcile_toml::persisted::load_snapshot(&config.store_path)
            .unwrap()
            .unwrap();
        let final_api = build_api(&config).unwrap();
        let final_list = final_api
            .list(LINK_API, "links", ListQuery::default())
            .unwrap();

        // ASSERT
        assert_eq!(applied["created"][0]["name"], json!("link0"));
        assert_eq!(applied["resource_version"], json!(1_u64));
        assert_eq!(entries_after_apply, vec![String::from("resources.toml")]);
        assert_eq!(after_apply["resource"][0]["spec"]["up"], json!(false));
        assert_eq!(after_apply["resource"][0]["status"], json!({}));
        assert_eq!(after_apply["resource"][0]["created_at"], json!(7_u64));
        assert_eq!(after_apply["resource"][0]["updated_at"], json!(7_u64));
        assert_eq!(status, json!({"resource_version": 2_u64}));
        assert_eq!(
            after_status["resource"][0]["status"],
            json!({"ready": true, "exists": true})
        );
        assert_eq!(
            after_status["resource"][0]["observed_generation"],
            json!(1_u64)
        );
        assert_eq!(after_status["resource"][0]["updated_at"], json!(7_u64));
        assert_eq!(restored["spec"]["type"], json!("dummy"));
        assert_eq!(restored["status"], json!({"ready": true, "exists": true}));
        assert_eq!(restored["resource_version"], json!(2_u64));
        assert_eq!(after_delete["resource_version"], json!(3_u64));
        assert_eq!(after_delete["resource"], json!([]));
        assert_eq!(final_list["items"], json!([]));
        assert_eq!(final_list["resource_version"], json!(3_u64));
    }

    #[test]
    fn finalizer_updates_persist_and_reload_restores_state() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let config = link_config(&directory);
        let api = build_api(&config).unwrap();
        api.apply(
            Some(TOML_CONTENT_TYPE),
            &apply_body(&[link_document("link0")]),
        )
        .unwrap();

        // ACT
        let updated = api
            .update_finalizers(
                LINK_API,
                "links",
                "link0",
                Precondition::default(),
                &finalizers_body(&["muak.dev/link"]),
            )
            .unwrap();
        let persisted = reconcile_toml::persisted::load_snapshot(&config.store_path)
            .unwrap()
            .unwrap();
        let reloaded = build_api(&config).unwrap();
        let restored = reloaded.get(LINK_API, "links", "link0", false).unwrap();

        // ASSERT
        assert_eq!(updated["api_version"], json!(LINK_API));
        assert_eq!(updated["kind"], json!("Link"));
        assert_eq!(updated["name"], json!("link0"));
        assert_eq!(updated["resource_version"], json!(2_u64));
        assert_eq!(
            persisted["resource"][0]["finalizers"],
            json!(["muak.dev/link"])
        );
        assert_eq!(persisted["resource"][0]["updated_at"], json!(7_u64));
        assert_eq!(restored["finalizers"], json!(["muak.dev/link"]));
        assert_eq!(restored["resource_version"], json!(2_u64));
    }

    #[test]
    fn status_persistence_failure_leaves_store_unchanged() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let config = link_config(&directory);
        let api = build_api(&config).unwrap();
        api.apply(
            Some(TOML_CONTENT_TYPE),
            &apply_body(&[link_document("link0")]),
        )
        .unwrap();
        std::fs::remove_file(&config.store_path).unwrap();
        std::fs::create_dir_all(&config.store_path).unwrap();

        // ACT
        let error = api
            .update_status(
                LINK_API,
                "links",
                "link0",
                Precondition::default(),
                &status_body(1, &json!({"ready": true, "exists": true})),
            )
            .unwrap_err();
        let fetched = api.get(LINK_API, "links", "link0", false).unwrap();

        // ASSERT
        assert_eq!(error, ApiError::Internal);
        assert_eq!(fetched["status"], json!({}));
        assert_eq!(fetched["resource_version"], json!(1_u64));
        assert_eq!(fetched["observed_generation"], json!(0_u64));
        assert_eq!(fetched["updated_at"], json!(7_u64));
    }

    #[test]
    fn finalizer_persistence_failure_leaves_store_unchanged() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let config = link_config(&directory);
        let api = build_api(&config).unwrap();
        api.apply(
            Some(TOML_CONTENT_TYPE),
            &apply_body(&[link_document("link0")]),
        )
        .unwrap();
        std::fs::remove_file(&config.store_path).unwrap();
        std::fs::create_dir_all(&config.store_path).unwrap();

        // ACT
        let error = api
            .update_finalizers(
                LINK_API,
                "links",
                "link0",
                Precondition::default(),
                &finalizers_body(&["muak.dev/link"]),
            )
            .unwrap_err();
        let fetched = api.get(LINK_API, "links", "link0", false).unwrap();

        // ASSERT
        assert_eq!(error, ApiError::Internal);
        assert_eq!(fetched["finalizers"], json!([]));
        assert_eq!(fetched["resource_version"], json!(1_u64));
        assert_eq!(fetched["updated_at"], json!(7_u64));
    }

    #[test]
    fn delete_persistence_failure_leaves_store_unchanged() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let config = link_config(&directory);
        let api = build_api(&config).unwrap();
        api.apply(
            Some(TOML_CONTENT_TYPE),
            &apply_body(&[link_document("link0")]),
        )
        .unwrap();
        std::fs::remove_file(&config.store_path).unwrap();
        std::fs::create_dir_all(&config.store_path).unwrap();

        // ACT
        let error = api
            .delete(LINK_API, "links", "link0", Precondition::default())
            .unwrap_err();
        let fetched = api.get(LINK_API, "links", "link0", false).unwrap();

        // ASSERT
        assert_eq!(error, ApiError::Internal);
        assert_eq!(fetched["name"], json!("link0"));
        assert_eq!(fetched["resource_version"], json!(1_u64));
        assert_eq!(fetched["deletion_timestamp"], Value::Null);
    }

    #[test]
    fn persistence_failure_maps_internal_and_leaves_store_unchanged() {
        // ARRANGE
        let directory = TempDir::new().unwrap();
        let config = link_config(&directory);
        let api = build_api(&config).unwrap();
        std::fs::create_dir_all(&config.store_path).unwrap();

        // ACT
        let error = api
            .apply(
                Some(TOML_CONTENT_TYPE),
                &apply_body(&[link_document("link0")]),
            )
            .unwrap_err();
        let listed = api.list(LINK_API, "links", ListQuery::default()).unwrap();
        let entries = dir_entries(config.store_path.parent().unwrap());

        // ASSERT
        assert_eq!(error, ApiError::Internal);
        assert_eq!(listed, json!({"items": [], "resource_version": 0_u64}));
        assert!(config.store_path.is_dir());
        assert_eq!(entries, vec![String::from("resources.toml")]);
    }

    #[test]
    fn toml_persistence_exposes_target_path() {
        // ARRANGE
        let path = PathBuf::from("/tmp/state/resources.toml");
        let persistence = TomlPersistence::new(&path);

        // ACT
        let exposed = persistence.path().to_path_buf();

        // ASSERT
        assert_eq!(exposed, path);
    }

    fn dir_entries(directory: &Path) -> Vec<String> {
        let mut entries = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect::<Vec<String>>();
        entries.sort();

        entries
    }
}
