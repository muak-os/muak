//! Secure Boot hierarchy resolution and firmware operations for updates.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use sbolt::keys::hierarchy::Bundle;
use sbolt::lifecycle::material::{self, Directory};
use sbolt::lifecycle::reconcile;

use super::SECRETS_DIR;

// Resolves the hierarchy for signing a staged update, generating one when none is persisted.
pub(super) fn resolve_hierarchy() -> Result<Bundle> {
    material::resolve(&directory(), "Muak").context("Failed to resolve Secure Boot keys")
}

// Loads the persisted hierarchy needed to remove an enrolled Platform Key.
pub(super) fn hierarchy_for_removal() -> Result<Option<Bundle>> {
    material::for_removal(&firmware::system(), &directory())
        .context("Failed to load Secure Boot keys for removal")
}

// Enrolls the Platform Key when the firmware does not have one.
pub(super) fn enroll_if_missing() -> Result<()> {
    reconcile::enroll_if_missing(&firmware::system(), &directory())
        .context("Failed to enroll Secure Boot keys into firmware")
}

// Removes the enrolled Platform Key using the persisted hierarchy.
pub(super) fn unenroll_if_present() -> Result<()> {
    reconcile::unenroll_if_present(&firmware::system(), &directory())
        .context("Failed to remove the Secure Boot Platform Key")
}

// Re-enrolls the persisted hierarchy after a rollback returns to Secure Boot.
pub(super) fn re_enroll_if_missing() -> Result<()> {
    reconcile::re_enroll_if_missing(&firmware::system(), &directory())
        .context("Failed to re-enroll Secure Boot keys")
}

// Removes the persisted signing material once enforcement is off.
pub(super) fn remove_hierarchy() {
    if let Err(e) = material::remove(&directory()) {
        kmsg::warn!("Failed to remove stale Secure Boot keys: {e}");
    }
}

fn dir() -> PathBuf {
    Path::new(SECRETS_DIR).join("secureboot")
}

fn directory() -> Directory {
    Directory::new(dir())
}
