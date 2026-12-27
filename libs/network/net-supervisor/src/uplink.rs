//! Uplink resolution shared by discovery and link events.

use netmodel::{InterfaceKind, LinkKind, Name};

use crate::{Supervisor, topology};

/// Resolves the single uplink the `auto` alias maps to.
pub(crate) fn resolve(supervisor: &Supervisor) -> Option<Name> {
    if let Some(bond) = topology::bond_name(supervisor) {
        return Some(bond);
    }

    if let Some(declared) = declared_ethernet(supervisor) {
        return Some(declared);
    }

    let mut carriers = supervisor
        .topology
        .links
        .iter()
        .filter(|link| link.kind == LinkKind::Ethernet && link.has_carrier());
    if let (Some(link), None) = (carriers.next(), carriers.next()) {
        return Some(link.name);
    }

    let mut links = supervisor
        .topology
        .links
        .iter()
        .filter(|link| link.kind == LinkKind::Ethernet);
    match (links.next(), links.next()) {
        (Some(link), None) => Some(link.name),
        _ => None,
    }
}

/// Returns true when `name` has carrier, following a bond's ports.
pub(crate) fn has_carrier(supervisor: &Supervisor, name: &Name) -> bool {
    if topology::bond(supervisor, name).is_some() {
        let ports = topology::bond_ports(supervisor, name);
        return supervisor
            .topology
            .links
            .iter()
            .any(|link| ports.contains(&link.name) && link.has_carrier());
    }

    supervisor
        .topology
        .links
        .iter()
        .any(|link| &link.name == name && link.has_carrier())
}

fn declared_ethernet(supervisor: &Supervisor) -> Option<Name> {
    let mut declared = None;
    for config in &supervisor.config.interfaces {
        if config.kind != InterfaceKind::Ethernet {
            continue;
        }
        if declared.is_some() || config.name == "auto" {
            return None;
        }
        declared = Some(config.name);
    }

    declared
}
