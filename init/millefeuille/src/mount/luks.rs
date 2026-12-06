//! LUKS key resolution.

use anyhow::{Context as _, Result};
use blockdev::discover;
use disk::role::Role;
use luks2::key::Passphrase;
use rustix::fs::{AtFlags, CWD, Mode, mkdirat, unlinkat};
use rustix::io::Errno;
use rustix::mount::{MountFlags, UnmountFlags, mount, unmount};

const ESP_MOUNT: &str = "/run/efi";
const ESP_KEY_NAME: &str = "luks";
const ESP_FSTYPE: &str = "vfat";

// Resolves the LUKS key for the given device: every TPM2 token when the TPM is available, the ESP key file otherwise.
pub(super) fn resolve_key(device: &str) -> Result<Option<Passphrase>> {
    match luks_seal::key::resolve(Some(device), try_esp_key) {
        Ok(key) => Ok(Some(key.into_passphrase())),
        Err(luks_seal::error::LuksSealError::MissingEspKey) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn try_esp_key() -> Option<Passphrase> {
    let candidates = discover::find_by_partname(Role::Esp.gpt_name());
    if candidates.is_empty() {
        kmsg::info!("LUKS key file skipped: ESP partition not found");
        return None;
    }

    let mut last_error = None;
    for esp in candidates {
        match read_esp_key(&esp) {
            Ok(key) => {
                kmsg::info!("LUKS key read from ESP {}", esp);
                return Some(key);
            }
            Err(error) => last_error = Some((esp, error)),
        }
    }

    if let Some((esp, error)) = last_error {
        kmsg::info!("LUKS key file skipped on ESP {}: {:#}", esp, error);
    }

    None
}

fn read_esp_key(device: &str) -> Result<Passphrase> {
    if let Err(error) = mkdirat(CWD, ESP_MOUNT, Mode::from_bits_truncate(0o755))
        && error != Errno::EXIST
    {
        return Err(error).with_context(|| format!("Failed to create {ESP_MOUNT}"));
    }

    let flags = MountFlags::RDONLY | MountFlags::NOSUID | MountFlags::NODEV;
    if let Err(error) = mount(device, ESP_MOUNT, ESP_FSTYPE, flags, None) {
        remove_mountpoint();
        return Err(error).with_context(|| format!("Failed to mount ESP {device} read-only"));
    }

    let result = read_key_file();
    if let Err(error) = unmount(ESP_MOUNT, UnmountFlags::empty()) {
        kmsg::warn!("Failed to unmount {}: {}", ESP_MOUNT, error);
    }
    remove_mountpoint();

    result
}

fn read_key_file() -> Result<Passphrase> {
    let path = format!("{ESP_MOUNT}/{ESP_KEY_NAME}");
    let bytes = std::fs::read(&path).with_context(|| format!("Failed to read {path}"))?;

    Ok(luks2::key::from_raw(bytes)?)
}

fn remove_mountpoint() {
    if let Err(error) = unlinkat(CWD, ESP_MOUNT, AtFlags::REMOVEDIR)
        && error != Errno::NOENT
    {
        kmsg::warn!("Failed to remove {}: {}", ESP_MOUNT, error);
    }
}
