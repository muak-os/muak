//! Factory reset handling for Secure Boot firmware variables.

use firmware::error::FirmwareError;
use firmware::variable::Store;
use secureboot::variables;

use super::material::HierarchyStore;
use crate::efi::enrollment;
use crate::error::{Result, SboltError};

/// Clears enrolled Secure Boot keys from firmware before a factory reset.
///
/// # Errors
///
/// Returns an error if keys are enrolled while the signing material is missing,
/// the stored hierarchy cannot be loaded, or clearing the keys fails.
pub fn clear<S: Store<Error = FirmwareError>, H: HierarchyStore>(
    store: &S,
    hierarchy: &H,
) -> Result<bool> {
    let keys_enrolled = [variables::PK, variables::KEK, variables::DB]
        .into_iter()
        .any(|id| store.exists(&id));
    if !keys_enrolled {
        return Ok(false);
    }

    if !hierarchy.exists() {
        return Err(SboltError::Context(
            "Secure Boot keys are enrolled but the signing material on STATE is missing; clear \
             the keys from firmware setup before resetting",
        ));
    }

    let bundle = hierarchy.load()?;

    enrollment::clear(store, &bundle)?;

    Ok(true)
}
