//! Validation of the declarative network interface list.

use super::{Config, InterfaceConfig, InterfaceKind};
use crate::error::{ConfigError, Result};

impl InterfaceConfig {
    /// Validates that the kind-specific block matches the interface type and that the interface is
    /// not its own VLAN parent.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::ValidationError`] when a bridge interface carries a VLAN block, when
    /// a VLAN interface carries a bridge block, when a bridge or VLAN interface lacks the block its
    /// type needs, when an Ethernet interface carries either block, or when a VLAN names itself as
    /// parent.
    pub(crate) fn validate(&self) -> Result<()> {
        if let Some(problem) = self.block_problem() {
            return Err(ConfigError::ValidationError(format!(
                "interface '{name}' {problem}",
                name = self.name
            )));
        }
        if self
            .vlan
            .as_ref()
            .is_some_and(|vlan| vlan.parent == self.name)
        {
            return Err(ConfigError::ValidationError(format!(
                "interface '{name}' cannot be its own vlan parent",
                name = self.name
            )));
        }

        Ok(())
    }

    const fn block_problem(&self) -> Option<&'static str> {
        match self.kind {
            InterfaceKind::Bridge if self.vlan.is_some() => {
                Some("is a bridge but has a vlan block")
            }
            InterfaceKind::Bridge if self.bridge.is_none() => {
                Some("is a bridge but has no bridge block")
            }
            InterfaceKind::Vlan if self.bridge.is_some() => {
                Some("is a vlan but has a bridge block")
            }
            InterfaceKind::Vlan if self.vlan.is_none() => Some("is a vlan but has no vlan block"),
            InterfaceKind::Ethernet if self.bridge.is_some() || self.vlan.is_some() => {
                Some("is an ethernet but has a bridge or vlan block")
            }
            InterfaceKind::Bridge | InterfaceKind::Vlan | InterfaceKind::Ethernet => None,
        }
    }

    fn validate_parent_chain(&self, config: &Config) -> Result<()> {
        let Some(vlan) = self.vlan.as_ref() else {
            return Ok(());
        };
        if self.parent_chain_cycles(config, vlan.parent, 0) {
            return Err(ConfigError::ValidationError(format!(
                "interface '{name}' is stacked on a vlan parent cycle",
                name = self.name
            )));
        }

        Ok(())
    }

    fn stacked_port(&self, config: &Config) -> Option<&netmodel::Name> {
        let bridge = self.bridge.as_ref()?;

        bridge
            .port
            .iter()
            .find(|port| is_stacked_on(&config.interfaces, **port, self.name))
    }

    fn parent_chain_cycles(&self, config: &Config, parent: netmodel::Name, hops: usize) -> bool {
        if parent == self.name || hops > config.interfaces.len() {
            return true;
        }

        match declared_vlan_parent(&config.interfaces, parent) {
            Some(next) => self.parent_chain_cycles(config, next, hops.saturating_add(1)),
            None => false,
        }
    }
}

/// Validates the interface list of a network config.
///
/// # Errors
///
/// Returns [`ConfigError::ValidationError`] when any interface rule is violated.
pub(crate) fn interfaces(config: &Config) -> Result<()> {
    if let Some(name) = duplicate_name(config) {
        return Err(ConfigError::ValidationError(format!(
            "interface '{name}' is declared more than once"
        )));
    }
    for interface in &config.interfaces {
        interface.validate()?;
        interface.validate_parent_chain(config)?;
        if let Some(port) = interface.stacked_port(config) {
            return Err(ConfigError::ValidationError(format!(
                "bridge '{bridge}' enslaves '{port}' which is stacked on it",
                bridge = interface.name
            )));
        }
    }

    Ok(())
}

fn duplicate_name(config: &Config) -> Option<&netmodel::Name> {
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

fn is_stacked_on(
    interfaces: &[InterfaceConfig],
    port: netmodel::Name,
    bridge: netmodel::Name,
) -> bool {
    interfaces.iter().any(|interface| {
        interface.name == port
            && interface.kind == InterfaceKind::Vlan
            && interface
                .vlan
                .as_ref()
                .is_some_and(|vlan| vlan.parent == bridge)
    })
}

fn declared_vlan_parent(
    interfaces: &[InterfaceConfig],
    name: netmodel::Name,
) -> Option<netmodel::Name> {
    interfaces
        .iter()
        .find(|interface| interface.name == name)
        .and_then(|interface| interface.vlan.as_ref())
        .map(|vlan| vlan.parent)
}
