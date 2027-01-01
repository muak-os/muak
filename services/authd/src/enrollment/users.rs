//! Authorized users and revoked certificates in the auth config.

use std::io::Write as _;
use std::path::Path;
use std::sync::RwLockReadGuard;

use anyhow::Result;
use config::auth;
use config::permission::Permission;
use fs_atomic_linux::{AllowOverwrite, AtomicFile};

/// Returns the current auth state, or `None` when the system is not installed.
pub(crate) fn state() -> Result<Option<RwLockReadGuard<'static, auth::State>>> {
    let state = auth::try_current()
        .map_err(|error| anyhow::anyhow!("Failed to reload auth config: {error}"))?;

    Ok(state)
}

/// Returns whether `fingerprint` already belongs to an authorized user.
pub(crate) fn is_authorized(fingerprint: &str) -> Result<bool> {
    Ok(state()?.is_some_and(|auth| {
        auth.users
            .iter()
            .any(|user| user.fingerprint == fingerprint)
    }))
}

/// Returns whether `fingerprint` has been revoked.
pub(crate) fn is_revoked(fingerprint: &str) -> Result<bool> {
    Ok(state()?.is_some_and(|auth| auth.revoked.iter().any(|revoked| revoked == fingerprint)))
}

/// Expands the permission patterns requested for a new user.
pub(crate) fn expand_permissions(patterns: &[String]) -> Result<Vec<Permission>> {
    let mut permissions = Vec::new();

    for pattern in patterns {
        permissions.extend(Permission::expand_pattern(pattern).map_err(anyhow::Error::msg)?);
    }

    Ok(permissions)
}

/// Adds an authorized user with `permissions` and writes the auth config to disk.
pub(crate) fn add(fingerprint: &str, permissions: Vec<Permission>) -> Result<()> {
    let mut auth_state = current()?;

    auth_state.users.push(auth::User {
        fingerprint: fingerprint.to_owned(),
        permissions,
    });

    write(&auth_state)
}

/// Removes the authorized user of `fingerprint`, revoking its certificate.
pub(crate) fn revoke(fingerprint: &str) -> Result<()> {
    let mut auth_state = current()?;

    auth_state
        .users
        .retain(|user| user.fingerprint != fingerprint);

    if !auth_state
        .revoked
        .iter()
        .any(|revoked| revoked == fingerprint)
    {
        auth_state.revoked.push(fingerprint.to_owned());
    }

    write(&auth_state)
}

fn current() -> Result<auth::State> {
    Ok(state()?.map_or_else(auth::State::default, |auth| auth::State::clone(&auth)))
}

fn write(state: &auth::State) -> Result<()> {
    let document = auth::serialize(state)?;
    AtomicFile::new(Path::new(auth::STATE_PATH), AllowOverwrite)
        .write(|file| file.write_all(document.as_bytes()))?;

    Ok(())
}
