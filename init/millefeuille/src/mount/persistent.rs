//! Persistent mounts for installed systems.

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use disk::role::Role;

use super::luks::resolve_key;

const STATE_CONFIG: &str = "/run/state/config.toml";

/// Mount persistent STATE and EPHEMERAL partitions if the system is installed.
pub(crate) fn persistent() -> bool {
    let state_devices = volume::discovery::candidates(Role::State);
    if state_devices.is_empty() {
        return false;
    }

    for state_dev in state_devices {
        if mount_candidate(&state_dev) {
            return true;
        }
    }

    false
}

fn mount_candidate(state_dev: &str) -> bool {
    match try_mount_persistent_candidate(state_dev) {
        Ok(()) => true,
        Err(error) => {
            kmsg::warn!("Ignoring STATE candidate {}: {:#}", state_dev, error);
            cleanup_mounts(state_dev);
            false
        }
    }
}

fn cleanup_mounts(state_dev: &str) {
    if let Err(error) = volume::fs::teardown_all() {
        let error = anyhow::Error::from(error);
        kmsg::warn!(
            "Failed to clean up the mounts of STATE candidate {}: {error:#}",
            state_dev
        );
    }
}

fn try_mount_persistent_candidate(state_dev: &str) -> Result<()> {
    let luks_key = resolve_key(state_dev)?;

    let Some(key) = luks_key else {
        bail!(
            "No LUKS key available for installed STATE partition {state_dev}; no TPM2 device and no ESP key file found"
        );
    };

    volume::luks::open(Role::State, state_dev, &key)
        .with_context(|| format!("Failed to open LUKS device: {state_dev}"))?;

    volume::fs::mount(Role::State)
        .with_context(|| format!("Failed to mount STATE partition: {state_dev}"))?;

    if !Path::new(STATE_CONFIG).exists() {
        bail!("STATE partition is missing config.toml");
    }

    kmsg::info!("Mounted STATE partition at /run/state");

    let ephemeral_device = volume::discovery::require(Role::Ephemeral)?;

    volume::luks::open(Role::Ephemeral, &ephemeral_device, &key)
        .with_context(|| format!("Failed to open LUKS device: {ephemeral_device}"))?;

    volume::fs::mount(Role::Ephemeral)
        .with_context(|| format!("Failed to mount EPHEMERAL partition: {ephemeral_device}"))?;

    kmsg::info!("Mounted EPHEMERAL partition at /run/ephemeral");

    volume::fs::enable_quota(Role::Ephemeral)
        .with_context(|| format!("Failed to enable quota on {ephemeral_device}"))?;

    Ok(())
}
