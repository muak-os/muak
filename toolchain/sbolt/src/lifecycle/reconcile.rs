//! Reconciliation of firmware Secure Boot variables with stored key material.

use firmware::error::FirmwareError;
use firmware::variable::Store;

use super::material::{HierarchyStore, pk_present};
use crate::efi::enrollment;
use crate::error::Result;

/// Enrolls the stored hierarchy when firmware has no Platform Key.
///
/// # Errors
///
/// Returns an error if Platform Key presence cannot be read, the stored
/// hierarchy cannot be loaded, or enrollment fails.
pub fn enroll_if_missing<S: Store<Error = FirmwareError>, H: HierarchyStore>(
    store: &S,
    hierarchy: &H,
) -> Result<()> {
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
pub fn unenroll_if_present<S: Store<Error = FirmwareError>, H: HierarchyStore>(
    store: &S,
    hierarchy: &H,
) -> Result<()> {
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
pub fn re_enroll_if_missing<S: Store<Error = FirmwareError>, H: HierarchyStore>(
    store: &S,
    hierarchy: &H,
) -> Result<()> {
    if pk_present(store)? || !hierarchy.exists() {
        return Ok(());
    }

    let bundle = hierarchy.load()?;

    enrollment::enroll(store, &bundle)
}
