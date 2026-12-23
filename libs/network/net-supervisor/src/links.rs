//! Link lifecycle events applied to the supervisor state.

use netmodel::{Link, LinkEvent, LinkId, Name};

use crate::actions::Action;
use crate::{State, Supervisor, dns, owner, topology};

/// Records the bond active port changes of a full link inventory.
pub(crate) fn observe_bonds(
    supervisor: &mut Supervisor,
    inventory: &[Link],
    journal: &mut net_observe::journal::Journal,
) {
    for link in inventory {
        let Some(state) = link.bond else {
            continue;
        };
        let Some(config) = topology::bond(supervisor, &link.name) else {
            continue;
        };
        if config.mode != netmodel::bond::Mode::ActiveBackup {
            continue;
        }
        let active = match state.active {
            Some(id) => match inventory.iter().find(|slave| slave.id == id) {
                Some(slave) => Some(slave.name),
                None => continue,
            },
            None => None,
        };
        if supervisor.topology.bond_active.get(&link.name).copied() == Some(state.active) {
            continue;
        }
        journal.record(
            net_observe::Level::Info,
            net_observe::Event::BondActivePortChanged {
                bond: link.name,
                active,
            },
        );
        supervisor
            .topology
            .bond_active
            .insert(link.name, state.active);
    }
}

/// Applies one link lifecycle event.
pub(crate) fn apply(supervisor: &mut Supervisor, event: &LinkEvent) {
    match *event {
        LinkEvent::Up { name, .. } => on_up(supervisor, &name),
        LinkEvent::Down { name, .. } => on_down(supervisor, &name),
        LinkEvent::Added { name, id, mac } => on_added(supervisor, &name, id, mac),
        LinkEvent::Deleted { name, .. } => on_deleted(supervisor, &name),
    }
}

/// Forgets `name` and every port it owned.
pub(crate) fn forget(supervisor: &mut Supervisor, name: &Name) {
    supervisor.topology.known.remove(name);
    supervisor.topology.physical.remove(name);
    supervisor.topology.links.retain(|link| &link.name != name);
    supervisor.topology.snapshots.remove(name);
    supervisor.topology.owners.remove(name);
    supervisor.topology.enslaved.remove(name);
    supervisor.topology.bond_active.remove(name);
    supervisor
        .topology
        .owners
        .retain(|_, owner| *owner != *name);
    supervisor
        .topology
        .enslaved
        .retain(|_, master| *master != *name);
}

fn on_up(supervisor: &mut Supervisor, name: &Name) {
    if matches!(
        supervisor.state.state,
        State::Initializing | State::Degraded
    ) && supervisor.state.uplink.is_none()
    {
        supervisor.queue.push_back(Action::Discover);
        return;
    }
    if owner::is_enslaved(supervisor, name) {
        refresh_owner(supervisor);
        topology::queue_bond_discovery(supervisor);
        return;
    }
    if supervisor.state.uplink.as_ref() == Some(name) || owner::owner(supervisor) == Some(name) {
        supervisor.state.ensure_operational();
    }
}

fn on_down(supervisor: &mut Supervisor, name: &Name) {
    if owner::is_enslaved(supervisor, name) {
        refresh_owner(supervisor);
        topology::queue_bond_discovery(supervisor);
        return;
    }
    if supervisor.state.uplink.as_ref() == Some(name) || owner::owner(supervisor) == Some(name) {
        supervisor.state.ensure_degraded();
    }
}

fn on_added(supervisor: &mut Supervisor, _name: &Name, _id: LinkId, _mac: mac::Mac) {
    supervisor.queue.push_back(Action::Discover);
}

fn on_deleted(supervisor: &mut Supervisor, name: &Name) {
    let registered = supervisor.topology.known.contains(name);
    let affected =
        supervisor.state.uplink.as_ref() == Some(name) || owner::owner(supervisor) == Some(name);
    forget(supervisor, name);
    if registered {
        supervisor
            .queue
            .push_back(Action::ShutdownInterface { name: *name });
    }

    if affected {
        supervisor.state.uplink = None;
        supervisor.state.ensure_degraded();
    }

    refresh_owner(supervisor);
    dns::flush(supervisor);
    supervisor.queue.push_back(Action::Discover);
}

fn refresh_owner(supervisor: &mut Supervisor) {
    let Some(owner) = owner::owner(supervisor).copied() else {
        return;
    };
    if !supervisor.topology.known.contains(&owner) {
        return;
    }
    supervisor
        .queue
        .push_back(Action::ReconcileInterface { name: owner });
}
