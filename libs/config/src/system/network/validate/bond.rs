//! Validation of bond interfaces and their slave ports.

use netmodel::bond::{FailOverMac, Mode, PrimaryReselect};

use super::{Config, InterfaceConfig, InterfaceKind, ports};
use crate::error::{ConfigError, Result};

/// Validates the bond rules that depend on a single interface.
///
/// # Errors
///
/// Returns [`ConfigError::ValidationError`] when a bond has no ports, monitors no link, lists an
/// invalid port, gives addresses to a slave, uses a MAC policy its mode rejects, names a primary
/// that is not a port or is invalid for the mode, or resets the primary policy without a primary.
pub(super) fn interface(config: &Config, interface: &InterfaceConfig) -> Result<()> {
    let Some(bond) = interface.bond.as_ref() else {
        return Ok(());
    };
    let name = interface.name;
    if bond.port.is_empty() {
        return Err(ConfigError::ValidationError(format!(
            "interface '{name}' is a bond but has no ports"
        )));
    }
    if bond.miimon == 0 {
        return Err(ConfigError::ValidationError(format!(
            "interface '{name}' has a miimon of 0 but a bond needs at least 1"
        )));
    }
    if bond.port.contains(&name) {
        return Err(ConfigError::ValidationError(format!(
            "interface '{name}' lists itself as a bond port"
        )));
    }
    if bond.port.iter().any(|port| *port == "auto") {
        return Err(ConfigError::ValidationError(format!(
            "interface '{name}' lists 'auto' as a bond port"
        )));
    }
    if let Some(port) = duplicate_port(&bond.port) {
        return Err(ConfigError::ValidationError(format!(
            "interface '{name}' lists port '{port}' more than once"
        )));
    }
    if let Some((port, family)) = addressed_port(config, &bond.port) {
        return Err(ConfigError::ValidationError(format!(
            "interface '{port}' is a bond port but declares {family} configuration"
        )));
    }
    if bond.fail_over_mac != FailOverMac::None && bond.mode != Mode::ActiveBackup {
        return Err(ConfigError::ValidationError(format!(
            "interface '{name}' cannot use fail_over_mac '{policy}' with mode '{mode}', use active-backup or fail_over_mac = \"none\"",
            policy = bond.fail_over_mac,
            mode = bond.mode
        )));
    }
    if let Some(primary) = bond.primary {
        if bond.mode != Mode::ActiveBackup {
            return Err(ConfigError::ValidationError(format!(
                "interface '{name}' cannot set primary '{primary}' with mode '{mode}', use active-backup",
                mode = bond.mode
            )));
        }
        if !bond.port.contains(&primary) {
            return Err(ConfigError::ValidationError(format!(
                "interface '{name}' sets primary '{primary}' but it is not a bond port"
            )));
        }
    }
    if bond.primary.is_none() && bond.primary_reselect != PrimaryReselect::Always {
        return Err(ConfigError::ValidationError(format!(
            "interface '{name}' sets primary_reselect '{policy}' without a primary",
            policy = bond.primary_reselect
        )));
    }
    if let Some((port, kind)) = foreign_port(config, &bond.port) {
        return Err(ConfigError::ValidationError(format!(
            "interface '{name}' has port '{port}' which is a declared {kind}"
        )));
    }

    Ok(())
}

/// Validates the bond rules that depend on the whole interface list.
///
/// # Errors
///
/// Returns [`ConfigError::ValidationError`] when a port has two masters or when more than one bond
/// is configured.
pub(super) fn interfaces(config: &Config) -> Result<()> {
    if let Some((port, first, second)) = shared_port(config) {
        return Err(ConfigError::ValidationError(format!(
            "port '{port}' is enslaved to both '{first}' and '{second}'"
        )));
    }
    if let Some(second) = second(config) {
        return Err(ConfigError::ValidationError(format!(
            "interface '{second}' is a second bond, only one bond is supported"
        )));
    }

    Ok(())
}

fn duplicate_port(ports: &[netmodel::Name]) -> Option<&netmodel::Name> {
    ports.iter().enumerate().find_map(|(index, port)| {
        ports
            .iter()
            .take(index)
            .any(|other| other == port)
            .then_some(port)
    })
}

fn addressed_port<'a>(
    config: &Config,
    ports: &'a [netmodel::Name],
) -> Option<(&'a netmodel::Name, &'static str)> {
    ports.iter().find_map(|port| {
        let interface = declared(config, *port)?;
        if interface
            .ipv4
            .as_ref()
            .is_some_and(|ipv4| ipv4.dhcp || !ipv4.addresses.is_empty())
        {
            return Some((port, "ipv4"));
        }
        if interface
            .ipv6
            .as_ref()
            .is_some_and(|ipv6| ipv6.autoconf || !ipv6.addresses.is_empty())
        {
            return Some((port, "ipv6"));
        }

        None
    })
}

fn foreign_port<'a>(
    config: &Config,
    ports: &'a [netmodel::Name],
) -> Option<(&'a netmodel::Name, &'static str)> {
    ports.iter().find_map(|port| {
        let interface = declared(config, *port)?;
        match interface.kind {
            InterfaceKind::Ethernet => None,
            InterfaceKind::Bond => Some((port, "bond")),
            InterfaceKind::Bridge => Some((port, "bridge")),
            InterfaceKind::Vlan => Some((port, "vlan")),
        }
    })
}

fn shared_port(config: &Config) -> Option<(netmodel::Name, netmodel::Name, netmodel::Name)> {
    config
        .interfaces
        .iter()
        .enumerate()
        .find_map(|(index, master)| {
            let candidates = ports(master);

            config
                .interfaces
                .iter()
                .skip(index.saturating_add(1))
                .find_map(|other| {
                    let port = candidates
                        .iter()
                        .find(|port| ports(other).contains(*port))?;

                    Some((*port, master.name, other.name))
                })
        })
}

fn second(config: &Config) -> Option<&netmodel::Name> {
    let mut bonds = config
        .interfaces
        .iter()
        .filter(|interface| interface.kind == InterfaceKind::Bond);

    bonds.next()?;
    bonds.next().map(|interface| &interface.name)
}

fn declared(config: &Config, name: netmodel::Name) -> Option<&InterfaceConfig> {
    config
        .interfaces
        .iter()
        .find(|interface| interface.name == name)
}
