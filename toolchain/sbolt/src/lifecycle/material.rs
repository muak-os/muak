//! Secure Boot signing hierarchy storage and resolution.

use std::path::PathBuf;

use firmware::error::FirmwareError;
use firmware::variable::Store;
use secureboot::query;

use crate::error::{Result, SboltError};
use crate::keys::hierarchy::Bundle;
use crate::keys::storage::{load_hierarchy, save_hierarchy};

/// Persisted storage for the Secure Boot signing hierarchy.
pub trait HierarchyStore {
    /// Returns whether stored key material exists.
    fn exists(&self) -> bool;

    /// Loads the stored key hierarchy.
    ///
    /// # Errors
    ///
    /// Returns an error if the stored key material cannot be read or decoded.
    fn load(&self) -> Result<Bundle>;

    /// Removes the stored key material.
    ///
    /// # Errors
    ///
    /// Returns an error if the stored key material cannot be removed.
    fn remove(&self) -> Result<()>;

    /// Persists the key hierarchy.
    ///
    /// # Errors
    ///
    /// Returns an error if the key material cannot be written.
    fn save(&self, bundle: &Bundle) -> Result<()>;
}

/// Directory-backed Secure Boot signing hierarchy.
pub struct Directory {
    path: PathBuf,
}

impl Directory {
    /// Wraps `path` as a directory-backed hierarchy store.
    #[must_use = "the store is the value the caller operates on"]
    pub fn new<P: Into<PathBuf>>(path: P) -> Self {
        Self { path: path.into() }
    }
}

impl HierarchyStore for Directory {
    fn exists(&self) -> bool {
        self.path.exists()
    }

    fn load(&self) -> Result<Bundle> {
        load_hierarchy(&self.path)
    }

    fn save(&self, bundle: &Bundle) -> Result<()> {
        save_hierarchy(bundle, &self.path)
    }

    fn remove(&self) -> Result<()> {
        match std::fs::remove_dir_all(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(SboltError::Io(error)),
        }
    }
}

/// Resolves the signing hierarchy, generating and persisting one when absent.
///
/// # Errors
///
/// Returns an error if the stored hierarchy cannot be loaded, or if generation
/// or persistence of a new hierarchy fails.
pub fn resolve<H: HierarchyStore>(hierarchy: &H, owner: &str) -> Result<Bundle> {
    if hierarchy.exists() {
        return hierarchy.load();
    }

    let bundle = Bundle::generate(owner)?;
    hierarchy.save(&bundle)?;

    Ok(bundle)
}

/// Loads the stored hierarchy needed to remove an enrolled Platform Key.
///
/// # Errors
///
/// Returns an error if Platform Key presence cannot be read, if the stored
/// hierarchy cannot be loaded, or if a Platform Key is enrolled while the
/// signing material is missing.
pub fn for_removal<S: Store<Error = FirmwareError>, H: HierarchyStore>(
    store: &S,
    hierarchy: &H,
) -> Result<Option<Bundle>> {
    if hierarchy.exists() {
        return Ok(Some(hierarchy.load()?));
    }

    if pk_present(store)? {
        return Err(SboltError::Context(
            "Cannot disable Secure Boot: the Platform Key is enrolled but the signing material \
             on STATE is missing, so it cannot be removed.",
        ));
    }

    Ok(None)
}

/// Removes the stored signing hierarchy.
///
/// # Errors
///
/// Returns an error if the stored key material cannot be removed.
pub fn remove<H: HierarchyStore>(hierarchy: &H) -> Result<()> {
    if !hierarchy.exists() {
        return Ok(());
    }

    hierarchy.remove()
}

/// Returns whether firmware holds a Platform Key.
///
/// # Errors
///
/// Returns an error if the Platform Key presence cannot be read from firmware.
pub(crate) fn pk_present<S: Store<Error = FirmwareError>>(store: &S) -> Result<bool> {
    query::pk_present(store).map_err(|source| SboltError::ReadVariable {
        name: "PK presence",
        source,
    })
}
