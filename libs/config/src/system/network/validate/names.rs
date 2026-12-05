//! Validation of interface names.

use super::Config;

/// Returns the first interface name declared more than once.
pub(super) fn duplicate_name(config: &Config) -> Option<&netmodel::Name> {
    config
        .interfaces
        .iter()
        .enumerate()
        .find(|&(index, interface)| {
            config
                .interfaces
                .iter()
                .take(index)
                .any(|other| other.name == interface.name)
        })
        .map(|(_, interface)| &interface.name)
}
