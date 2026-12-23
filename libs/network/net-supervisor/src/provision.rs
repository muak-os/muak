//! Declarative address and ownership provisioning.

use netmodel::{InterfaceConfig, InterfaceKind, Name};

use crate::actions::Action;
use crate::{Supervisor, topology, view};

/// Queues link creation, port enslavement, and address configuration.
pub(crate) fn all(supervisor: &mut Supervisor) {
    let rounds = supervisor.config.interfaces.len().saturating_add(1);
    for _ in 0..rounds {
        let before = supervisor.queue.len();
        queue_links(supervisor, InterfaceKind::Bond);
        queue_links(supervisor, InterfaceKind::Bridge);
        queue_links(supervisor, InterfaceKind::Vlan);
        if supervisor.queue.len() == before {
            break;
        }
    }
    for index in 0..supervisor.config.interfaces.len() {
        addresses(supervisor, index);
    }
}

/// Reapplies one configured interface during reconciliation.
pub(crate) fn reconcile_interface(supervisor: &mut Supervisor, index: usize) {
    let (has, name) = {
        let Some(config) = supervisor.config.interfaces.get(index) else {
            return;
        };
        (has_config(config), supervisor.resolve_name(config.name))
    };
    queue_link(supervisor, index);
    if !has {
        return;
    }
    let Some(name) = name else {
        return;
    };
    let target = resolve_owner(supervisor, &name);
    queue_reapply(supervisor, index, target);
}

/// Queues the address configuration of every interface the `master` bridge owns.
pub(crate) fn configure_master(supervisor: &mut Supervisor, master: &Name) {
    for index in 0..supervisor.config.interfaces.len() {
        let Some(config) = supervisor.config.interfaces.get(index) else {
            return;
        };
        if !has_config(config) {
            continue;
        }
        let Some(name) = supervisor.resolve_name(config.name) else {
            continue;
        };
        if &resolve_owner(supervisor, &name) == master {
            queue_reapply(supervisor, index, *master);
        }
    }
}

/// Queues address configuration for a non-bridge link that just became ready.
pub(crate) fn configure_link(supervisor: &mut Supervisor, name: &Name) {
    for index in 0..supervisor.config.interfaces.len() {
        let Some(config) = supervisor.config.interfaces.get(index) else {
            return;
        };
        if !has_config(config) || config.kind == InterfaceKind::Bridge {
            continue;
        }
        let Some(resolved) = supervisor.resolve_name(config.name) else {
            continue;
        };
        if is_bond_port(supervisor, &resolved) {
            continue;
        }
        if &resolved != name || resolve_owner(supervisor, &resolved) != *name {
            continue;
        }
        queue_reapply(supervisor, index, *name);
    }
}

/// Queues address configuration for the interface at `index` through `target`.
pub(crate) fn queue_configure(supervisor: &mut Supervisor, index: usize, target: Name) {
    let Some(config) = supervisor.config.interfaces.get(index) else {
        return;
    };
    if !has_config(config) || !supervisor.topology.known.contains(&target) {
        return;
    }
    supervisor.queue.push_back(Action::Configure {
        #[cfg(any(feature = "ipv4", feature = "ipv6"))]
        index,
        target,
    });
}

/// Reconciles an interface through `target`, configuring it when its methods stopped.
pub(crate) fn queue_reapply(supervisor: &mut Supervisor, index: usize, target: Name) {
    let Some(config) = supervisor.config.interfaces.get(index) else {
        return;
    };
    if !has_config(config) || !supervisor.topology.known.contains(&target) {
        return;
    }
    let active = supervisor
        .topology
        .snapshots
        .get(&target)
        .is_some_and(view::is_active);
    if active {
        supervisor
            .queue
            .push_back(Action::ReconcileInterface { name: target });
    } else {
        supervisor.queue.push_back(Action::Configure {
            #[cfg(any(feature = "ipv4", feature = "ipv6"))]
            index,
            target,
        });
    }
}

/// Returns the bridge that owns `name` as a port, or `name` itself.
pub(crate) fn resolve_owner(supervisor: &Supervisor, name: &Name) -> Name {
    let Some(uplink) = supervisor.state.uplink.as_ref() else {
        return *name;
    };

    supervisor
        .config
        .interfaces
        .iter()
        .enumerate()
        .find(|&(index, config)| {
            config.kind == InterfaceKind::Bridge
                && topology::bridge_port_for(supervisor, index, uplink).as_ref() == Some(name)
        })
        .map_or(*name, |(_, config)| config.name)
}

/// Returns true when the interface declares configuration for an enabled family.
pub(crate) const fn has_config(iface: &InterfaceConfig) -> bool {
    (cfg!(feature = "ipv4") && iface.ipv4.is_some())
        || (cfg!(feature = "ipv6") && iface.ipv6.is_some())
}

fn addresses(supervisor: &mut Supervisor, index: usize) {
    let Some(config) = supervisor.config.interfaces.get(index) else {
        return;
    };
    if !has_config(config) {
        return;
    }
    let Some(name) = supervisor.resolve_name(config.name) else {
        return;
    };
    if is_bond_port(supervisor, &name) {
        return;
    }
    let owner = resolve_owner(supervisor, &name);
    queue_configure(supervisor, index, owner);
}

fn queue_links(supervisor: &mut Supervisor, kind: InterfaceKind) {
    for index in 0..supervisor.config.interfaces.len() {
        let Some(config) = supervisor.config.interfaces.get(index) else {
            return;
        };
        if config.kind == kind {
            queue_link(supervisor, index);
        }
    }
}

fn queue_link(supervisor: &mut Supervisor, index: usize) {
    let Some(kind) = supervisor
        .config
        .interfaces
        .get(index)
        .map(|config| config.kind)
    else {
        return;
    };
    match kind {
        InterfaceKind::Bond => topology::queue_bond(supervisor, index),
        InterfaceKind::Bridge => {
            topology::queue_bridge(supervisor, index);
        }
        InterfaceKind::Vlan => topology::queue_vlan(supervisor, index),
        InterfaceKind::Ethernet => {}
    }
}

fn is_bond_port(supervisor: &Supervisor, name: &Name) -> bool {
    supervisor
        .config
        .interfaces
        .iter()
        .filter(|config| config.kind == InterfaceKind::Bond && config.bond.is_some())
        .filter_map(|config| supervisor.resolve_name(config.name))
        .any(|bond| topology::bond_ports(supervisor, &bond).contains(name))
}
