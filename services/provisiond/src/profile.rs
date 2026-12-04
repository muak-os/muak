//! Loading of the booted medium's profile.

use anyhow::{Context as _, Result};
use wizard::domain::profile::Profile;

/// Loads the booted medium's profile.
///
/// # Errors
///
/// Returns an error when the boot image carries no readable profile or it fails validation.
pub(crate) fn load() -> Result<Profile> {
    let profile = Profile::load_from_medium()
        .with_context(|| format!("failed to load the booted profile {}", medium::PROFILE_PATH))?;
    kmsg::info!("Loaded booted profile from {}", medium::PROFILE_PATH);

    Ok(profile)
}
