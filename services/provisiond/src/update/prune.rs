//! Prunes the TPM2 tokens that cannot match an image the ESP can boot.

use std::fs::File;
use std::path::{Path, PathBuf};

use ::disk::role::Role;
use anyhow::{Context as _, Result};
use volume::discovery;

use crate::efi;

/// Drops the TPM2 tokens of the STATE and EPHEMERAL LUKS2 headers that no image on the ESP can unseal, so a boot stops
/// trying the tokens of long gone images.
pub(crate) fn stale_tokens() {
    let Some(efi_device) = discovery::device(Role::Esp) else {
        kmsg::warn!("Cannot prune the TPM2 tokens: EFI partition not found");
        return;
    };

    let policies = match bootable_policies(&efi_device) {
        Ok(policies) => policies,
        Err(error) => {
            kmsg::warn!("Cannot prune the TPM2 tokens: {error:#}");
            return;
        }
    };

    for role in [Role::State, Role::Ephemeral] {
        let Some(device) = discovery::device(role) else {
            continue;
        };
        if let Err(error) = luks_seal::token::prune_device(&device, &policies) {
            let error = anyhow::Error::from(error);
            kmsg::warn!("Failed to prune the TPM2 tokens of {device}: {error:#}");
        }
    }
}

fn bootable_policies(efi_device: &str) -> Result<Vec<[u8; 32]>> {
    efi::mount(efi_device).context("Failed to mount the EFI partition")?;
    let policies = measured_policies();
    efi::unmount();

    policies
}

fn measured_policies() -> Result<Vec<[u8; 32]>> {
    bootable_files(Path::new(efi::MOUNT_POINT))
        .iter()
        .map(|path| measured_policy(path))
        .collect()
}

fn bootable_files(root: &Path) -> Vec<PathBuf> {
    let boot_path = esp::arch::Arch::current().boot_path();
    let backup = efi::backup_path(root, boot_path);
    let mut files = Vec::with_capacity(2);
    files.push(root.join(boot_path));
    if backup.exists() {
        files.push(backup);
    }

    files
}

fn measured_policy(path: &Path) -> Result<[u8; 32]> {
    let mut file =
        File::open(path).with_context(|| format!("Failed to measure {}", path.display()))?;
    let measured = uki::measure::from_reader(&mut file)
        .with_context(|| format!("Failed to measure {}", path.display()))?;

    Ok(luks_seal::measurement::expected_policy(measured.as_slice()))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn write_boot_files(root: &Path, with_backup: bool) -> (PathBuf, PathBuf) {
        let boot_path = esp::arch::Arch::current().boot_path();
        let current = root.join(boot_path);
        let backup = efi::backup_path(root, boot_path);
        fs::create_dir_all(current.parent().expect("the boot path has a parent"))
            .expect("the boot directory should be created");
        fs::write(&current, b"uki").expect("the boot image should be written");
        if with_backup {
            fs::write(&backup, b"old-uki").expect("the backup image should be written");
        }

        (current, backup)
    }

    #[test]
    fn bootable_files_lists_only_the_current_image() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");
        let (current, _backup) = write_boot_files(dir.path(), false);

        // ACT
        let files = bootable_files(dir.path());

        // ASSERT
        assert_eq!(files, vec![current]);
    }

    #[test]
    fn bootable_files_lists_the_backup_when_it_exists() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");
        let (current, backup) = write_boot_files(dir.path(), true);

        // ACT
        let files = bootable_files(dir.path());

        // ASSERT
        assert_eq!(files, vec![current, backup]);
    }
}
