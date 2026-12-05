//! Link lifecycle events applied to the supervisor state.

use netmodel::{Link, LinkEvent, Name};

use crate::actions::Action;
use crate::{State, Supervisor, dns, failover, owner, reconcile, topology};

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
            Some(index) => match inventory.iter().find(|slave| slave.index == index) {
                Some(slave) => Some(slave.name),
                None => continue,
            },
            None => None,
        };
        if supervisor.bond_active.get(&link.name).copied() == Some(state.active) {
            continue;
        }
        journal.record(
            net_observe::Level::Info,
            net_observe::Event::BondActivePortChanged {
                bond: link.name,
                active,
            },
        );
        supervisor.bond_active.insert(link.name, state.active);
    }
}

/// Applies one link lifecycle event.
pub(crate) fn apply(supervisor: &mut Supervisor, event: &LinkEvent) {
    match *event {
        LinkEvent::Up { name, .. } => on_up(supervisor, &name),
        LinkEvent::Down { name, .. } => on_down(supervisor, &name),
        LinkEvent::Added { name, index, mac } => on_added(supervisor, &name, index, mac),
        LinkEvent::Deleted { name, .. } => on_deleted(supervisor, &name),
        LinkEvent::Error(_) => reconcile::run(supervisor),
    }
}

/// Forgets `name` and every port it owned.
pub(crate) fn forget(supervisor: &mut Supervisor, name: &Name) {
    supervisor.known.remove(name);
    supervisor.physical.remove(name);
    supervisor.links.retain(|link| &link.name != name);
    supervisor.snapshots.remove(name);
    supervisor.owners.remove(name);
    supervisor.enslaved.remove(name);
    supervisor.bond_active.remove(name);
    supervisor.owners.retain(|_, owner| *owner != *name);
    supervisor.enslaved.retain(|_, master| *master != *name);
}

fn on_up(supervisor: &mut Supervisor, name: &Name) {
    if matches!(
        supervisor.state.state,
        State::Initializing | State::Degraded
    ) && supervisor.state.primary.is_none()
    {
        supervisor.queue.push_back(Action::Discover);
        return;
    }
    if owner::is_enslaved(supervisor, name) {
        refresh_owner(supervisor);
        topology::queue_bond_discovery(supervisor);
        return;
    }
    if supervisor.state.primary.as_ref() == Some(name) {
        failover::handle_primary_recovery(supervisor, name);
        return;
    }
    if supervisor.state.backups.contains(name) {
        failover::handle_backup_recovery(supervisor, name);
    }
}

fn on_down(supervisor: &mut Supervisor, name: &Name) {
    if owner::is_enslaved(supervisor, name) {
        refresh_owner(supervisor);
        topology::queue_bond_discovery(supervisor);
        return;
    }
    if supervisor.state.primary.as_ref() == Some(name) {
        failover::handle_primary_failure(supervisor, name);
    }
}

fn on_added(supervisor: &mut Supervisor, _name: &Name, _index: u32, _mac: mac::Mac) {
    supervisor.queue.push_back(Action::Discover);
}

fn on_deleted(supervisor: &mut Supervisor, name: &Name) {
    let registered = supervisor.known.contains(name);
    forget(supervisor, name);
    if registered {
        supervisor
            .queue
            .push_back(Action::ShutdownInterface { name: *name });
    }

    if supervisor.state.primary.as_ref() == Some(name) {
        failover::handle_primary_removed(supervisor, name);
    } else {
        supervisor.state.backups.retain(|backup| backup != name);
    }

    refresh_owner(supervisor);
    dns::flush(supervisor);
    supervisor.queue.push_back(Action::Discover);
}

fn refresh_owner(supervisor: &mut Supervisor) {
    let Some(owner) = owner::owner(supervisor).copied() else {
        return;
    };
    if !supervisor.known.contains(&owner) {
        return;
    }
    supervisor
        .queue
        .push_back(Action::ReconcileInterface { name: owner });
}
