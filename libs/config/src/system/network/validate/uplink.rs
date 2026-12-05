//! Validation of the declared uplink Ethernet interface.

use super::{Config, InterfaceKind};
use crate::error::{ConfigError, Result};

/// Validates that the declared Ethernet interfaces leave a single uplink.
///
/// # Errors
///
/// Returns [`ConfigError::ValidationError`] when a bond is configured and a declared Ethernet is
/// not one of its ports, or when no bond is configured and more than one Ethernet is declared.
pub(super) fn interfaces(config: &Config) -> Result<()> {
    let ethernet = || {
        config
            .interfaces
            .iter()
            .filter(|interface| interface.kind == InterfaceKind::Ethernet)
    };

    let Some(bond) = config
        .interfaces
        .iter()
        .find(|interface| interface.kind == InterfaceKind::Bond)
    else {
        return match ethernet().nth(1) {
            Some(second) => Err(ConfigError::ValidationError(format!(
                "interface '{name}' is a second uplink, aggregate the ports with a bond",
                name = second.name
            ))),
            None => Ok(()),
        };
    };

    let ports = bond
        .bond
        .as_ref()
        .map_or_default(|bond| bond.port.as_slice());
    match ethernet().find(|interface| !ports.contains(&interface.name)) {
        Some(stray) => Err(ConfigError::ValidationError(format!(
            "interface '{name}' is not a port of bond '{bond}', add it to the bond or remove it",
            name = stray.name,
            bond = bond.name
        ))),
        None => Ok(()),
    }
}
