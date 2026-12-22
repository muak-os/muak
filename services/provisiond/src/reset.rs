//! Factory reset functionality for removing STATE and EPHEMERAL partitions.

use ::disk::role::Role;
use ::firmware::error::FirmwareError;
use ::firmware::variable::Store;
use anyhow::{Context as _, Result};
use blockdev::discover;
use partdev::manage;
use sbolt::lifecycle::material::Directory;
use sbolt::lifecycle::reset;

use crate::secrets;

/// Performs a factory reset by deleting the STATE and EPHEMERAL partitions.
///
/// # Errors
///
/// Returns an error when the enrolled Secure Boot keys cannot be removed, when
/// their signing material is missing, or when a partition cannot be deleted.
pub(crate) fn factory_restore() -> Result<()> {
    kmsg::info!("Starting factory reset...");

    clear_secureboot(&firmware::system())?;

    volume::fs::unmount(Role::State)?;
    volume::fs::unmount(Role::Ephemeral)?;

    if let Err(error) = volume::luks::close(Role::State) {
        let error = anyhow::Error::from(error);
        kmsg::warn!("Failed to close LUKS STATE mapping (may not exist): {error:#}");
    }
    if let Err(error) = volume::luks::close(Role::Ephemeral) {
        let error = anyhow::Error::from(error);
        kmsg::warn!("Failed to close LUKS EPHEMERAL mapping (may not exist): {error:#}");
    }

    let state_device =
        volume::discovery::require(Role::State).context("STATE partition not found on any disk")?;
    let state_disk = discover::parent_disk(&state_device)
        .map(|name| format!("/dev/{name}"))
        .context("Failed to resolve the disk carrying the STATE partition")?;
    delete_role(&state_disk, Role::State)?;
    delete_role(&state_disk, Role::Ephemeral)?;

    kmsg::info!("Factory reset complete");

    Ok(())
}

fn clear_secureboot<S: Store<Error = FirmwareError>>(store: &S) -> Result<()> {
    let directory = Directory::new(secrets::secureboot_dir());

    if reset::clear(store, &directory).context("Failed to remove Secure Boot keys")? {
        kmsg::info!("Secure Boot keys removed from firmware");
    }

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
