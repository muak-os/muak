//! Factory reset functionality for removing STATE and EPHEMERAL partitions.

use std::path::Path;

use ::disk::role::Role;
use ::firmware::variable::Store;
use ::secureboot::variables;
use anyhow::{Context as _, Result, bail};
use blockdev::discover;
use partdev::manage;
use sbolt::efi::enrollment;
use sbolt::keys::storage::load_hierarchy;

use crate::disk;
use crate::disk::roles;
use crate::secrets::SECRETS_DIR;

/// Performs a factory reset by deleting the STATE and EPHEMERAL partitions.
///
/// # Errors
///
/// Returns an error when the enrolled Secure Boot keys cannot be removed, when
/// their signing material is missing, or when a partition cannot be deleted.
pub(crate) fn factory_reset() -> Result<()> {
    kmsg::info!("Starting factory reset...");

    clear_secureboot(&firmware::system(), Path::new(SECRETS_DIR))?;

    disk::mount::unmount("/run/state")?;
    disk::mount::unmount("/run/ephemeral")?;

    if let Err(e) = luks2::close(Role::State.dm_name()) {
        kmsg::warn!("Failed to close LUKS STATE mapping (may not exist): {}", e);
    }
    if let Err(e) = luks2::close(Role::Ephemeral.dm_name()) {
        kmsg::warn!(
            "Failed to close LUKS EPHEMERAL mapping (may not exist): {}",
            e
        );
    }

    let state_device =
        roles::device(Role::State).context("STATE partition not found on any disk")?;
    let state_disk = discover::parent_disk(&state_device)
        .map(|name| format!("/dev/{name}"))
        .context("Failed to resolve the disk carrying the STATE partition")?;
    delete_role(&state_disk, Role::State)?;
    delete_role(&state_disk, Role::Ephemeral)?;

    kmsg::info!("Factory reset complete");

    Ok(())
}

fn clear_secureboot<S: Store>(store: &S, secrets_dir: &Path) -> Result<()> {
    let keys_enrolled = [variables::PK, variables::KEK, variables::DB]
        .into_iter()
        .any(|id| store.exists(&id));
    if !keys_enrolled {
        return Ok(());
    }

    let dir = secrets_dir.join("secureboot");
    if !dir.exists() {
        bail!(
            "Secure Boot keys are enrolled but the signing material on STATE is missing; \
             clear the keys from firmware setup before resetting"
        );
    }

    let hierarchy = load_hierarchy(&dir).context("Failed to load Secure Boot keys for removal")?;
    enrollment::clear(store, &hierarchy).context("Failed to remove Secure Boot keys")?;
    kmsg::info!("Secure Boot keys removed from firmware");

    Ok(())
}

fn delete_role(disk: &str, role: Role) -> Result<()> {
    let name = role.gpt_name();
    match manage::partition_number(disk, name)? {
        Some(number) => {
            manage::delete_partitions(disk, &[number])?;
            kmsg::info!("Deleted the '{name}' partition from {disk}");
        }
        None => kmsg::info!("No '{name}' partition found on {disk}, nothing to delete"),
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use core::cell::RefCell;

    use ::firmware::variable::{Id, Update};
    use sbolt::keys::hierarchy::Bundle;
    use sbolt::keys::storage::save_hierarchy;

    use super::*;

    #[derive(Default)]
    struct FakeStore {
        variables: RefCell<Vec<(Id, Vec<u8>)>>,
        writes: RefCell<Vec<Id>>,
    }

    impl FakeStore {
        fn with(self, id: Id, payload: Vec<u8>) -> Self {
            self.variables.borrow_mut().push((id, payload));
            self
        }

        fn writes(&self) -> Vec<Id> {
            self.writes.borrow().clone()
        }
    }

    impl Store for FakeStore {
        type Error = firmware::error::FirmwareError;

        fn exists(&self, id: &Id) -> bool {
            self.variables.borrow().iter().any(|entry| entry.0 == *id)
        }

        fn is_available(&self) -> bool {
            true
        }

        fn is_boot(&self) -> bool {
            true
        }

        fn prepare(&self) -> Result<bool, Self::Error> {
            Ok(true)
        }

        fn read(&self, id: &Id, visit: &mut dyn FnMut(&[u8]) -> bool) -> Result<bool, Self::Error> {
            Ok(visit_variable(&self.variables, id, visit))
        }

        fn write(&self, update: Update<'_>) -> Result<(), Self::Error> {
            let id = *update.id();
            self.writes.borrow_mut().push(id);
            self.variables.borrow_mut().retain(|entry| entry.0 != id);

            Ok(())
        }
    }

    fn visit_variable(
        variables: &RefCell<Vec<(Id, Vec<u8>)>>,
        id: &Id,
        visit: &mut dyn FnMut(&[u8]) -> bool,
    ) -> bool {
        let payload = variables
            .borrow()
            .iter()
            .find(|entry| entry.0 == *id)
            .map(|entry| entry.1.clone());
        let Some(payload) = payload else {
            return false;
        };
        visit(&payload);

        true
    }

    #[test]
    fn clear_secureboot_removes_enrolled_keys() {
        // ARRANGE
        let secrets_dir = tempfile::tempdir().expect("temp dir");
        let hierarchy = Bundle::generate("Reset").expect("generate hierarchy");
        save_hierarchy(&hierarchy, &secrets_dir.path().join("secureboot")).expect("save hierarchy");
        let store = FakeStore::default()
            .with(variables::PK, vec![1])
            .with(variables::KEK, vec![1])
            .with(variables::DB, vec![1]);

        // ACT
        clear_secureboot(&store, secrets_dir.path()).expect("clear Secure Boot keys");

        // ASSERT
        assert!(!store.exists(&variables::PK), "PK must be removed");
        assert!(!store.exists(&variables::KEK), "KEK must be removed");
        assert!(!store.exists(&variables::DB), "db must be removed");
    }

    #[test]
    fn clear_secureboot_removes_keys_left_without_a_platform_key() {
        // ARRANGE
        let secrets_dir = tempfile::tempdir().expect("temp dir");
        let hierarchy = Bundle::generate("Reset Leftovers").expect("generate hierarchy");
        save_hierarchy(&hierarchy, &secrets_dir.path().join("secureboot")).expect("save hierarchy");
        let store = FakeStore::default()
            .with(variables::KEK, vec![1])
            .with(variables::DB, vec![1]);

        // ACT
        let result = clear_secureboot(&store, secrets_dir.path());

        // ASSERT
        result.expect("leftover keys without a PK must be removed");
        assert!(!store.exists(&variables::KEK), "KEK must be removed");
        assert!(!store.exists(&variables::DB), "db must be removed");
    }

    #[test]
    fn clear_secureboot_rejects_missing_signing_material() {
        // ARRANGE
        let secrets_dir = tempfile::tempdir().expect("temp dir");
        let store = FakeStore::default().with(variables::PK, vec![1]);

        // ACT
        let result = clear_secureboot(&store, secrets_dir.path());

        // ASSERT
        result.expect_err("missing signing material must fail");
        assert!(store.writes().is_empty(), "no firmware write may happen");
    }

    #[test]
    fn clear_secureboot_is_noop_without_platform_key() {
        // ARRANGE
        let secrets_dir = tempfile::tempdir().expect("temp dir");
        let store = FakeStore::default();

        // ACT
        let result = clear_secureboot(&store, secrets_dir.path());

        // ASSERT
        result.expect("no enrolled key must succeed");
        assert!(store.writes().is_empty(), "no firmware write may happen");
    }
}
