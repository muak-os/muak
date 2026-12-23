//! Link creation for bridges and VLANs, port enslavement, stale port cleanup, and parent readiness.

use netmodel::{InterfaceKind, LinkSpec, Name};

use crate::Supervisor;
use crate::actions::Action;

/// Ensures the bridge at `index` exists and enslaves its port.
pub(crate) fn queue_bridge(supervisor: &mut Supervisor, index: usize) -> bool {
    let Some(port) = bridge_port(supervisor, index) else {
        return false;
    };
    if !supervisor.topology.known.contains(&port) && !link_queued(supervisor, &port) {
        return false;
    }
    let Some(config) = supervisor.config.interfaces.get(index) else {
        return false;
    };
    let Some(bridge) = config.bridge.as_ref() else {
        return false;
    };
    let name = config.name;
    let spec = LinkSpec::from(bridge);

    if (!supervisor.topology.known.contains(&name) || !is_up(supervisor, &name))
        && !link_queued(supervisor, &name)
    {
        supervisor
            .queue
            .push_back(Action::EnsureLink { name, spec });
    }
    if supervisor.topology.enslaved.get(&port) != Some(&name)
        && !enslave_queued(supervisor, &port, &name)
    {
        supervisor
            .queue
            .push_back(Action::Enslave { port, master: name });
    }
    release_stale(supervisor, &name, &[port]);

    true
}

/// Queues a discovery when a bond is configured.
pub(crate) fn queue_bond_discovery(supervisor: &mut Supervisor) {
    if bond_name(supervisor).is_some() {
        supervisor.queue.push_back(Action::Discover);
    }
}

/// Ensures the bond at `index` exists and enslaves its usable ports.
pub(crate) fn queue_bond(supervisor: &mut Supervisor, index: usize) {
    let Some((name, spec, ports)) = bond_spec(supervisor, index) else {
        return;
    };

    if (!supervisor.topology.known.contains(&name) || !is_up(supervisor, &name))
        && !link_queued(supervisor, &name)
    {
        supervisor
            .queue
            .push_back(Action::EnsureLink { name, spec });
    }
    for port in &ports {
        if supervisor.topology.enslaved.get(port) != Some(&name)
            && !enslave_queued(supervisor, port, &name)
        {
            supervisor.queue.push_back(Action::Enslave {
                port: *port,
                master: name,
            });
        }
    }
    release_stale(supervisor, &name, &ports);
}

/// Ensures the VLAN at `index` exists once its parent link is usable.
pub(crate) fn queue_vlan(supervisor: &mut Supervisor, index: usize) {
    let Some((name, parent, id)) = vlan_spec(supervisor, index) else {
        return;
    };
    if !parent_ready(supervisor, &parent) {
        return;
    }

    if supervisor.topology.known.contains(&name) && is_up(supervisor, &name) {
        return;
    }
    if !link_queued(supervisor, &name) {
        supervisor.queue.push_back(Action::EnsureLink {
            name,
            spec: LinkSpec::Vlan { parent, id },
        });
    }
}

/// Resolves the port a bridge should attach to, expanding the `auto` alias.
pub(crate) fn bridge_port(supervisor: &Supervisor, index: usize) -> Option<Name> {
    let uplink = supervisor.state.uplink.as_ref()?;

    bridge_port_for(supervisor, index, uplink)
}

/// Resolves the port of the bridge at `index` against `uplink`.
pub(crate) fn bridge_port_for(
    supervisor: &Supervisor,
    index: usize,
    uplink: &Name,
) -> Option<Name> {
    let port = supervisor
        .config
        .interfaces
        .get(index)?
        .bridge
        .as_ref()
        .and_then(|bridge| bridge.port.first());

    match port {
        Some(port) if *port == "auto" => Some(*uplink),
        Some(port) => Some(*port),
        None => Some(*uplink),
    }
}

/// Returns the resolved name of the first configured bond.
pub(crate) fn bond_name(supervisor: &Supervisor) -> Option<Name> {
    supervisor
        .config
        .interfaces
        .iter()
        .find(|config| config.kind == InterfaceKind::Bond && config.bond.is_some())
        .and_then(|config| supervisor.resolve_name(config.name))
}

/// Returns the configuration of the bond resolved to `name`.
pub(crate) fn bond<'a>(
    supervisor: &'a Supervisor,
    name: &Name,
) -> Option<&'a netmodel::bond::Config> {
    supervisor
        .config
        .interfaces
        .iter()
        .find(|config| {
            config.kind == InterfaceKind::Bond
                && supervisor.resolve_name(config.name).as_ref() == Some(name)
        })
        .and_then(|config| config.bond.as_ref())
}

/// Returns the resolved ports of `bond`, excluding the bond itself.
pub(crate) fn bond_ports(supervisor: &Supervisor, bond: &Name) -> Vec<Name> {
    let Some(spec) = self::bond(supervisor, bond) else {
        return Vec::new();
    };

    spec.port
        .iter()
        .filter_map(|port| supervisor.resolve_name(*port))
        .filter(|port| port != bond)
        .collect()
}

fn bond_spec(supervisor: &Supervisor, index: usize) -> Option<(Name, LinkSpec, Vec<Name>)> {
    let config = supervisor.config.interfaces.get(index)?;
    if config.kind != InterfaceKind::Bond {
        return None;
    }
    let bond = config.bond.as_ref()?;
    let name = supervisor.resolve_name(config.name)?;
    let ports = bond_ports(supervisor, &name)
        .into_iter()
        .filter(|port| supervisor.topology.known.contains(port) || link_queued(supervisor, port))
        .collect();

    Some((name, LinkSpec::from(bond), ports))
}

fn link_queued(supervisor: &Supervisor, name: &Name) -> bool {
    supervisor.queue.iter().any(|action| {
        matches!(
            action,
            Action::EnsureLink { name: queued, .. } if queued == name
        )
    })
}

fn enslave_queued(supervisor: &Supervisor, port: &Name, master: &Name) -> bool {
    supervisor.queue.iter().any(|action| {
        matches!(
            action,
            Action::Enslave { port: queued_port, master: queued_master }
                if queued_port == port && queued_master == master
        )
    })
}

fn vlan_spec(supervisor: &Supervisor, index: usize) -> Option<(Name, Name, netmodel::VlanId)> {
    let config = supervisor.config.interfaces.get(index)?;
    if config.kind != InterfaceKind::Vlan {
        return None;
    }
    let vlan = config.vlan.as_ref()?;
    let name = supervisor.resolve_name(config.name)?;
    let parent = supervisor.resolve_name(vlan.parent)?;

    Some((name, parent, vlan.id))
}

fn is_up(supervisor: &Supervisor, name: &Name) -> bool {
    supervisor
        .topology
        .links
        .iter()
        .any(|link| link.name == *name && link.is_admin_up())
}

fn parent_ready(supervisor: &Supervisor, parent: &Name) -> bool {
    supervisor.topology.known.contains(parent) || link_queued(supervisor, parent)
}

fn release_stale(supervisor: &mut Supervisor, master: &Name, desired: &[Name]) {
    let stale: Vec<Name> = supervisor
        .topology
        .enslaved
        .iter()
        .filter(|&(port, owner)| owner == master && !desired.contains(port))
        .map(|(port, _)| *port)
        .collect();
    for port in stale {
        supervisor.topology.enslaved.remove(&port);
        supervisor.topology.owners.insert(port, port);
        supervisor.queue.push_back(Action::Detach { port });
    }
}
