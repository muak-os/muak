//! Cache access shared by the wizard and the provisioning daemon.

use std::path::PathBuf;

use koci::pull;

/// Cache access strategy for pulls, as defined by the koci pull module.
pub type Strategy = pull::Strategy;

/// The resolved cache root, or `None` when the cache is disabled.
#[must_use = "callers must handle the cache being disabled"]
pub fn root() -> Option<PathBuf> {
    pull::cache::root()
}
