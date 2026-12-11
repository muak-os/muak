//! Feedback from interface controllers, links, and bridge topology.

use crate::{Supervisor, dns, owner, provision, view};

/// Stores a controller snapshot and reacts to an owner change.
pub(crate) fn on_snapshot(
    supervisor: &mut Supervisor,
    name: &netmodel::Name,
    snapshot: &iface::Snapshot,
) {
    supervisor.snapshots.insert(*name, snapshot.clone());
    if owner::owner(supervisor).is_none_or(|owner| owner != name) {
        return;
    }

    let failed = view::is_failed(snapshot);
    if failed {
        supervisor.state.ensure_degraded();
    }
    if !failed && view::is_configured(snapshot) && snapshot.link.has_carrier() {
        supervisor.state.ensure_operational();
    }
    dns::flush(supervisor);
}

/// Registers a link that reported ready.
pub(crate) fn on_link_ready(
    supervisor: &mut Supervisor,
    name: &netmodel::Name,
    index: u32,
    mac: mac::Mac,
    state: netmodel::LinkState,
) {
    supervisor.known.insert(*name);
    supervisor.owners.insert(*name, *name);
    if supervisor
        .state
        .l3_owner
        .is_none_or(|owner| !supervisor.known.contains(&owner))
    {
        supervisor.state.l3_owner = Some(*name);
    }
    upsert_link(supervisor, name, index, mac, state);
    provision::configure_link(supervisor, name);
    dns::flush(supervisor);
}

/// Records a port that joined a bridge.
pub(crate) fn on_enslaved(
    supervisor: &mut Supervisor,
    port: &netmodel::Name,
    master: &netmodel::Name,
) {
    supervisor.known.insert(*master);
    supervisor.owners.insert(*port, *master);
    supervisor.enslaved.insert(*port, *master);
    supervisor.state.l3_owner = Some(*master);
    provision::configure_master(supervisor, master);
    dns::flush(supervisor);
}

/// Records a port that left its bridge.
pub(crate) fn on_detached(supervisor: &mut Supervisor, port: &netmodel::Name) {
    supervisor.enslaved.remove(port);
    supervisor.owners.insert(*port, *port);
    dns::flush(supervisor);
}

fn upsert_link(
    supervisor: &mut Supervisor,
    name: &netmodel::Name,
    index: u32,
    mac: mac::Mac,
    state: netmodel::LinkState,
) {
    if let Some(link) = supervisor.links.iter_mut().find(|link| &link.name == name) {
        link.admin = state.admin();
        link.carrier = state.carrier();
        return;
    }

    supervisor.links.push(netmodel::Link {
        name: *name,
        index,
        mac,
        mtu: 1500,
        admin: state.admin(),
        carrier: state.carrier(),
        is_virtual: false,
        master: None,
        bond: None,
    });
}
