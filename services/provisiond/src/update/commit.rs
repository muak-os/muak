//! Commits a validated update to the EFI partition.

use std::path::Path;

use ::disk::role::Role;
use anyhow::{Context as _, Result, bail};
use luks2::key::Passphrase;
use sbolt::lifecycle::material::{self, Directory};
use sbolt::lifecycle::reconcile;
use uki::measure::{self, MeasuredSection};

use super::{UPDATE_DIR, snapshot};
use crate::{cache, efi, secrets};

/// Applies a staged update by deploying the UKI and resealing the LUKS key.
pub(super) async fn apply() -> Result<()> {
    kmsg::info!("Validation succeeded, committing update");

    let (efi_device, state_device, ephemeral_device) = tokio::task::spawn_blocking(move || {
        (
            volume::discovery::device(Role::Esp),
            volume::discovery::device(Role::State),
            volume::discovery::device(Role::Ephemeral),
        )
    })
    .await
    .context("Failed to scan for partition devices")?;
    let efi_device = efi_device.ok_or_else(|| anyhow::anyhow!("EFI partition not found"))?;

    let update_dir = Path::new(UPDATE_DIR);
    let assets_dir = update_dir.join("assets");
    let staged = update_dir.join("staged.efi");
    let signed_uki = assets_dir.join("uki.efi");

    std::fs::copy(&signed_uki, &staged)
        .with_context(|| format!("copy {} to {}", signed_uki.display(), staged.display()))?;

    let mut staged_file = std::fs::File::open(&staged)
        .with_context(|| format!("Failed to open staged UKI {}", staged.display()))?;
    let measured = measure::from_reader(&mut staged_file)
        .context("Failed to read UKI sections from the staged image")?;
    let sections: &[MeasuredSection] = measured.as_slice();

    let luks_key = match luks_seal::key::resolve(state_device.as_deref(), || {
        secrets::read_esp_key(&efi_device)
    })? {
        luks_seal::LuksKey::Tpm(key) => {
            kmsg::info!("LUKS key unsealed from a TPM2 token, resealing it");
            reseal_luks_key(
                &key,
                state_device.as_deref(),
                ephemeral_device.as_deref(),
                sections,
            )?;
            None
        }
        luks_seal::LuksKey::Esp(key) => {
            kmsg::info!("LUKS key read from the ESP key file, not resealing");
            Some(key)
        }
    };

    kmsg::info!("Reading the staged system config");
    let secureboot_enabled = config::system::host()?.secureboot;

    let directory = Directory::new(secrets::secureboot_dir());
    if secureboot_enabled {
        kmsg::info!("Secure Boot enabled, enrolling keys");
        reconcile::enroll_if_missing(&firmware::system(), &directory)
            .context("Failed to enroll Secure Boot keys into firmware")?;
    } else {
        kmsg::info!("Secure Boot disabled, unenrolling keys");
        reconcile::unenroll_if_present(&firmware::system(), &directory)
            .context("Failed to remove the Secure Boot Platform Key")?;
    }

    kmsg::info!("Opening the staged UKI {}", staged.display());
    let mut uki_file = std::fs::File::open(&staged)
        .with_context(|| format!("Failed to open staged UKI {}", staged.display()))?;
    let uki_len = uki_file
        .metadata()
        .with_context(|| format!("Failed to get metadata for {}", staged.display()))?
        .len();

    kmsg::info!("Mounting the EFI partition {efi_device}");
    efi::mount(&efi_device)?;
    kmsg::info!("Writing the new UKI ({uki_len} bytes) to the EFI partition");
    efi::write_file(
        Path::new(efi::MOUNT_POINT),
        esp::arch::Arch::current().boot_path(),
        uki_len,
        &mut uki_file,
    )?;
    kmsg::info!("New UKI deployed to the EFI partition");
    remove_previous_config();
    if let Some(ref key) = luks_key {
        kmsg::info!("Writing the LUKS key to the EFI partition");
        efi::write_bytes(Path::new(efi::MOUNT_POINT), "luks", key)?;
    }
    efi::discard_previous(
        Path::new(efi::MOUNT_POINT),
        esp::arch::Arch::current().boot_path(),
    )?;
    efi::unmount();

    kmsg::info!("Update committed to the boot partition");

    warn_on_version_mismatch();

    cache::enforce();

    if !secureboot_enabled && let Err(e) = material::remove(&directory) {
        kmsg::warn!("Failed to remove stale Secure Boot keys: {e}");
    }

    if let Err(e) = std::fs::remove_dir_all(update_dir) {
        eprintln!("Failed to cleanup update work dir: {e}");
    }

    Ok(())
}

fn remove_previous_config() {
    if let Err(e) = std::fs::remove_file(snapshot::CONFIG_PREV_PATH)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        kmsg::error!("Failed to remove {}: {e}", snapshot::CONFIG_PREV_PATH);
    }
}

fn warn_on_version_mismatch() {
    let Ok(artifact) = medium::version() else {
        return;
    };
    let Ok(raw) = std::fs::read_to_string(config::system::CONFIG_PATH) else {
        return;
    };
    let Ok(Some(staged)) = config::document::version(&raw) else {
        return;
    };

    if artifact != staged {
        kmsg::warn!(
            "Booted artifact version {artifact} differs from staged config release.version {staged}"
        );
    }
}

fn reseal_luks_key(
    key: &Passphrase,
    state_device: Option<&str>,
    ephemeral_device: Option<&str>,
    sections: &[MeasuredSection],
) -> Result<()> {
    if !luks_seal::tpm::available() {
        bail!("TPM2 disappeared during the reseal");
    }

    let luks_seal::tpm::SealResult::Sealed(token) = luks_seal::tpm::seal(key, sections)? else {
        bail!("TPM2 sealing unexpectedly returned an ESP key")
    };
    if ephemeral_device.is_none() {
        kmsg::warn!("EPHEMERAL partition not found; TPM2 token not re-sealed to EPHEMERAL");
    }
    let devices: Vec<&str> = [state_device, ephemeral_device]
        .into_iter()
        .flatten()
        .collect();
    kmsg::info!(
        "Adding the LUKS key as a new TPM2 token to {}",
        devices.join(", ")
    );
    luks_seal::token::add_to_devices(&token, &devices)?;
    kmsg::info!("LUKS key re-sealed to TPM2 with new PCR#11 values");

    Ok(())
}
