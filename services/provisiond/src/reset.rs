//! Factory reset functionality for removing STATE and EPHEMERAL partitions.

use std::path::Path;

use ::disk::role::Role;
use ::firmware::variable::Store;
use anyhow::{Context as _, Result};
use blockdev::discover;
use partdev::manage;
use sbolt::lifecycle::material::Directory;
use sbolt::lifecycle::reset;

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
    let directory = Directory::new(secrets_dir.join("secureboot"));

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
