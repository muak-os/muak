//! Reconciliation of firmware Secure Boot variables with stored key material.

use firmware::variable::Store;
use secureboot::query;

use super::material::HierarchyStore;
use crate::efi::enrollment;
use crate::error::{Result, SboltError};

/// Enrolls the stored hierarchy when firmware has no Platform Key.
///
/// # Errors
///
/// Returns an error if Platform Key presence cannot be read, the stored
/// hierarchy cannot be loaded, or enrollment fails.
pub fn enroll_if_missing<S: Store, H: HierarchyStore>(store: &S, hierarchy: &H) -> Result<()> {
    if pk_present(store)? {
        return Ok(());
    }

    let bundle = hierarchy.load()?;

    enrollment::enroll(store, &bundle)
}

/// Removes the enrolled Platform Key using the stored hierarchy.
///
/// # Errors
///
/// Returns an error if Platform Key presence cannot be read, the stored
/// hierarchy cannot be loaded, or removal fails.
pub fn unenroll_if_present<S: Store, H: HierarchyStore>(store: &S, hierarchy: &H) -> Result<()> {
    if !pk_present(store)? {
        return Ok(());
    }

    let bundle = hierarchy.load()?;

    enrollment::unenroll(store, &bundle)
}

/// Re-enrolls the stored hierarchy when firmware has no Platform Key.
///
/// # Errors
///
/// Returns an error if Platform Key presence cannot be read, the stored
/// hierarchy cannot be loaded, or enrollment fails.
pub fn re_enroll_if_missing<S: Store, H: HierarchyStore>(store: &S, hierarchy: &H) -> Result<()> {
    if pk_present(store)? || !hierarchy.exists() {
        return Ok(());
    }

    let bundle = hierarchy.load()?;

    enrollment::enroll(store, &bundle)
}

fn pk_present<S: Store>(store: &S) -> Result<bool> {
    query::pk_present(store).map_err(|e| SboltError::EfiVar(format!("read PK presence: {e}")))
}
