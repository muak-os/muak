//! Role-based partition discovery.

use blockdev::discover;
use disk::role::Role;

use crate::error::{Result, VolumeError};

/// Every device carrying the GPT partition name of `role`.
#[must_use = "callers need the candidates to pick a partition"]
pub fn candidates(role: Role) -> Vec<String> {
    discover::find_by_partname(role.gpt_name())
}

/// First device carrying the GPT partition name of `role`.
#[must_use = "callers must handle a missing partition"]
pub fn device(role: Role) -> Option<String> {
    candidates(role).into_iter().next()
}

/// Device carrying `role`.
///
/// # Errors
///
/// Returns [`VolumeError::MissingRole`] when no partition carries the role.
pub fn require(role: Role) -> Result<String> {
    device(role).ok_or(VolumeError::MissingRole { role })
}
