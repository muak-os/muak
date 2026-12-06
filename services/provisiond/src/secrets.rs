//! ESP key file and Secure Boot secret locations.

use std::path::{Path, PathBuf};

use luks2::key::Passphrase;

use crate::efi;

/// Base directory for secrets.
pub(crate) const SECRETS_DIR: &str = "/run/state/secrets";

/// Directory holding the Secure Boot signing hierarchy.
pub(crate) fn secureboot_dir() -> PathBuf {
    Path::new(SECRETS_DIR).join("secureboot")
}

/// Reads the plaintext LUKS key from the key file of the ESP on `efi_device`.
pub(crate) fn read_esp_key(efi_device: &str) -> Option<Passphrase> {
    if let Err(error) = efi::mount(efi_device) {
        eprintln!("Failed to mount EFI partition {efi_device} for the LUKS key: {error:#}");
        return None;
    }

    let path = Path::new(efi::MOUNT_POINT).join("luks");
    let key = match std::fs::read(&path) {
        Ok(bytes) => match luks2::key::from_raw(bytes) {
            Ok(key) => Some(key),
            Err(error) => {
                eprintln!("Rejected LUKS key from the ESP: {error:#}");
                None
            }
        },
        Err(error) => {
            eprintln!(
                "Failed to read the LUKS key from {}: {error}",
                path.display()
            );
            None
        }
    };
    efi::unmount();

    key
}
