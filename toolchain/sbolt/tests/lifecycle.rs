mod common;

#[cfg(test)]
mod tests {
    use firmware::variable::Store as _;
    use sbolt::error::SboltError;
    use sbolt::keys::hierarchy::Bundle;
    use sbolt::keys::storage::save_hierarchy;
    use sbolt::lifecycle::material::{self, Directory, HierarchyStore as _};
    use sbolt::lifecycle::{reconcile, reset};
    use secureboot::variables::{DB, KEK, PK};

    use crate::common::Firmware;

    fn seeded_directory(temp: &tempfile::TempDir, owner: &str) -> (Directory, Bundle) {
        let path = temp.path().join("secureboot");
        let bundle = Bundle::generate(owner).expect("generate hierarchy");
        save_hierarchy(&bundle, &path).expect("save hierarchy");

        (Directory::new(path), bundle)
    }

    #[test]
    fn resolve_generates_and_saves_when_absent() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let directory = Directory::new(temp.path().join("secureboot"));

        // ACT
        let bundle = material::resolve(&directory, "Resolve").expect("resolve hierarchy");

        // ASSERT
        assert!(directory.exists(), "generated hierarchy must be saved");
        let stored = directory.load().expect("load saved hierarchy");
        assert_eq!(stored.owner_guid, bundle.owner_guid);
    }

    #[test]
    fn resolve_loads_existing_hierarchy() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, bundle) = seeded_directory(&temp, "Resolve Existing");

        // ACT
        let resolved = material::resolve(&directory, "Ignored").expect("resolve hierarchy");

        // ASSERT
        assert_eq!(resolved.owner_guid, bundle.owner_guid);
    }

    #[test]
    fn resolve_rejects_malformed_material() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("secureboot");
        std::fs::create_dir_all(&path).expect("create hierarchy directory");
        std::fs::write(path.join("pk.key"), b"not pem").expect("write malformed key");
        let directory = Directory::new(path);

        // ACT
        let result = material::resolve(&directory, "Malformed");

        // ASSERT
        assert!(
            result.is_err(),
            "malformed stored material must fail to load"
        );
    }

    #[test]
    fn for_removal_returns_none_without_material_or_platform_key() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let directory = Directory::new(temp.path().join("secureboot"));
        let store = Firmware::ready();

        // ACT
        let hierarchy = material::for_removal(&store, &directory).expect("resolve for removal");

        // ASSERT
        assert!(hierarchy.is_none(), "no material and no PK must yield none");
    }

    #[test]
    fn for_removal_returns_stored_hierarchy_without_reading_firmware() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, bundle) = seeded_directory(&temp, "Removal");
        let store = Firmware::ready().with_variable(PK, vec![1]).failing_reads();

        // ACT
        let hierarchy = material::for_removal(&store, &directory).expect("resolve for removal");

        // ASSERT
        let hierarchy = hierarchy.expect("stored hierarchy must be returned");
        assert_eq!(hierarchy.owner_guid, bundle.owner_guid);
    }

    #[test]
    fn for_removal_rejects_enrolled_platform_key_without_material() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let directory = Directory::new(temp.path().join("secureboot"));
        let store = Firmware::ready().with_variable(PK, vec![1]);

        // ACT
        let result = material::for_removal(&store, &directory);

        // ASSERT
        assert!(
            matches!(result, Err(SboltError::Context(_))),
            "an enrolled PK without material must fail"
        );
    }

    #[test]
    fn for_removal_fails_closed_on_read_errors() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let directory = Directory::new(temp.path().join("secureboot"));
        let store = Firmware::ready().failing_reads();

        // ACT
        let result = material::for_removal(&store, &directory);

        // ASSERT
        let Err(error) = result else {
            panic!("an unreadable store must fail closed");
        };
        assert!(
            matches!(error, SboltError::ReadVariable { .. }),
            "an unreadable store must fail closed"
        );
        assert!(
            error.to_string().contains("read PK presence"),
            "the failure must pin the PK presence read: {error}"
        );
    }

    #[test]
    fn enroll_if_missing_propagates_read_errors() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Enroll Failing Reads");
        let store = Firmware::ready().failing_reads();

        // ACT
        let result = reconcile::enroll_if_missing(&store, &directory);

        // ASSERT
        assert!(
            matches!(result, Err(SboltError::ReadVariable { .. })),
            "reconciliation must propagate the read error"
        );
        assert!(store.writes().is_empty(), "no firmware write may happen");
    }

    #[test]
    fn remove_deletes_stored_hierarchy() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Delete");

        // ACT
        material::remove(&directory).expect("remove hierarchy");

        // ASSERT
        assert!(!directory.exists(), "stored hierarchy must be deleted");
    }

    #[test]
    fn remove_is_noop_without_material() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let directory = Directory::new(temp.path().join("secureboot"));

        // ACT
        let result = material::remove(&directory);

        // ASSERT
        result.expect("removing absent material must succeed");
        assert!(!directory.exists(), "nothing must be created");
    }

    #[test]
    fn remove_rejects_removal_failure() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("secureboot");
        std::fs::write(&path, b"not a directory").expect("write hierarchy placeholder");
        let directory = Directory::new(path);

        // ACT
        let result = material::remove(&directory);

        // ASSERT
        assert!(result.is_err(), "a failed removal must fail");
    }

    #[test]
    fn enroll_if_missing_skips_when_platform_key_present() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let directory = Directory::new(temp.path().join("secureboot"));
        let store = Firmware::ready().with_variable(PK, vec![1]);

        // ACT
        reconcile::enroll_if_missing(&store, &directory).expect("enroll if missing");

        // ASSERT
        assert!(store.writes().is_empty(), "no firmware write may happen");
    }

    #[test]
    fn enroll_if_missing_enrolls_when_platform_key_absent() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Enroll");
        let store = Firmware::ready();

        // ACT
        reconcile::enroll_if_missing(&store, &directory).expect("enroll if missing");

        // ASSERT
        let written: Vec<_> = store.writes().into_iter().map(|(id, _)| id).collect();
        assert_eq!(written, vec![DB, KEK, PK]);
    }

    #[test]
    fn enroll_if_missing_rejects_unavailable_storage() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Enroll Not Ready");
        let store = Firmware::ready().not_ready();

        // ACT
        let result = reconcile::enroll_if_missing(&store, &directory);

        // ASSERT
        assert!(result.is_err(), "unavailable storage must fail enrollment");
        assert!(store.writes().is_empty(), "no firmware write may happen");
    }

    #[test]
    fn enroll_if_missing_rejects_failing_write() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Enroll Failing");
        let store = Firmware::ready().failing_on(DB);

        // ACT
        let result = reconcile::enroll_if_missing(&store, &directory);

        // ASSERT
        assert!(result.is_err(), "a failed write must fail enrollment");
    }

    #[test]
    fn enroll_if_missing_rejects_ignored_write() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Enroll Ignored");
        let store = Firmware::ready().ignoring_writes_on(DB);

        // ACT
        let result = reconcile::enroll_if_missing(&store, &directory);

        // ASSERT
        assert!(result.is_err(), "an ignored write must fail verification");
    }

    #[test]
    fn enroll_if_missing_rejects_dropped_write() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Enroll Dropped");
        let store = Firmware::ready().dropping_writes();

        // ACT
        let result = reconcile::enroll_if_missing(&store, &directory);

        // ASSERT
        assert!(result.is_err(), "a dropped write must fail verification");
    }

    #[test]
    fn unenroll_if_present_skips_when_platform_key_absent() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let directory = Directory::new(temp.path().join("secureboot"));
        let store = Firmware::ready();

        // ACT
        reconcile::unenroll_if_present(&store, &directory).expect("unenroll if present");

        // ASSERT
        assert!(store.writes().is_empty(), "no firmware write may happen");
    }

    #[test]
    fn unenroll_if_present_unenrolls_when_platform_key_present() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Unenroll");
        let store = Firmware::ready().with_variable(PK, vec![1]);

        // ACT
        reconcile::unenroll_if_present(&store, &directory).expect("unenroll if present");

        // ASSERT
        assert!(!store.exists(&PK), "PK must be removed");
    }

    #[test]
    fn unenroll_if_present_rejects_kept_platform_key() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Unenroll Kept");
        let store = Firmware::ready()
            .with_variable(PK, vec![1])
            .keeping_deletes();

        // ACT
        let result = reconcile::unenroll_if_present(&store, &directory);

        // ASSERT
        assert!(result.is_err(), "a kept PK must fail unenrollment");
        assert!(store.exists(&PK), "PK must still be present");
    }

    #[test]
    fn re_enroll_if_missing_skips_without_stored_material() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let directory = Directory::new(temp.path().join("secureboot"));
        let store = Firmware::ready();

        // ACT
        reconcile::re_enroll_if_missing(&store, &directory).expect("re-enroll if missing");

        // ASSERT
        assert!(store.writes().is_empty(), "no firmware write may happen");
    }

    #[test]
    fn re_enroll_if_missing_enrolls_when_platform_key_absent() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Re-enroll");
        let store = Firmware::ready();

        // ACT
        reconcile::re_enroll_if_missing(&store, &directory).expect("re-enroll if missing");

        // ASSERT
        let written: Vec<_> = store.writes().into_iter().map(|(id, _)| id).collect();
        assert_eq!(written, vec![DB, KEK, PK]);
    }

    #[test]
    fn re_enroll_if_missing_skips_when_platform_key_present() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Re-enroll Present");
        let store = Firmware::ready().with_variable(PK, vec![1]);

        // ACT
        reconcile::re_enroll_if_missing(&store, &directory).expect("re-enroll if missing");

        // ASSERT
        assert!(store.writes().is_empty(), "no firmware write may happen");
    }

    #[test]
    fn clear_removes_enrolled_keys() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Reset");
        let store = Firmware::ready()
            .with_variable(PK, vec![1])
            .with_variable(KEK, vec![1])
            .with_variable(DB, vec![1]);

        // ACT
        let cleared = reset::clear(&store, &directory).expect("clear Secure Boot keys");

        // ASSERT
        assert!(cleared, "clear must report that keys were removed");
        assert!(!store.exists(&PK), "PK must be removed");
        assert!(!store.exists(&KEK), "KEK must be removed");
        assert!(!store.exists(&DB), "db must be removed");
    }

    #[test]
    fn clear_removes_keys_left_without_a_platform_key() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let (directory, _bundle) = seeded_directory(&temp, "Reset Leftovers");
        let store = Firmware::ready()
            .with_variable(KEK, vec![1])
            .with_variable(DB, vec![1]);

        // ACT
        let cleared =
            reset::clear(&store, &directory).expect("leftover keys without a PK must be removed");

        // ASSERT
        assert!(cleared, "clear must report that keys were removed");
        assert!(!store.exists(&KEK), "KEK must be removed");
        assert!(!store.exists(&DB), "db must be removed");
    }

    #[test]
    fn clear_rejects_missing_signing_material() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let directory = Directory::new(temp.path().join("secureboot"));
        let store = Firmware::ready().with_variable(PK, vec![1]);

        // ACT
        let result = reset::clear(&store, &directory);

        // ASSERT
        assert!(
            matches!(result, Err(SboltError::Context(_))),
            "missing signing material must fail"
        );
        assert!(store.writes().is_empty(), "no firmware write may happen");
    }

    #[test]
    fn clear_is_noop_without_enrolled_keys() {
        // ARRANGE
        let temp = tempfile::tempdir().expect("temp dir");
        let directory = Directory::new(temp.path().join("secureboot"));
        let store = Firmware::ready();

        // ACT
        let cleared = reset::clear(&store, &directory).expect("no enrolled key must succeed");

        // ASSERT
        assert!(!cleared, "clear must report that nothing was removed");
        assert!(store.writes().is_empty(), "no firmware write may happen");
    }
}
