//! Feedback from interface controllers, links, and bridge topology.

use crate::{State, Supervisor, dns, owner, provision, view};

/// Stores a controller snapshot and reacts to an owner change.
pub(crate) fn on_snapshot(
    supervisor: &mut Supervisor,
    name: &netmodel::Name,
    snapshot: &iface::Snapshot,
) {
    supervisor
        .topology
        .snapshots
        .insert(*name, snapshot.clone());
    let is_owner = owner::owner(supervisor) == Some(name);
    if !is_owner && !owner::is_configured_target(supervisor, name) {
        return;
    }

    let failed = view::is_failed(snapshot);
    if failed {
        supervisor.state.ensure_degraded();
    }
    if !failed && view::is_configured(snapshot) && snapshot.link.has_carrier() {
        supervisor.state.ensure_operational();
        supervisor.state.transition(State::Ready);
    }
    dns::flush(supervisor);
}

/// Registers a link that reported ready.
pub(crate) fn on_link_ready(
    supervisor: &mut Supervisor,
    name: &netmodel::Name,
    id: netmodel::LinkId,
    mac: mac::Mac,
    mtu: u32,
    state: netmodel::LinkState,
) {
    supervisor.topology.known.insert(*name);
    supervisor.topology.owners.insert(*name, *name);
    if supervisor
        .state
        .l3_owner
        .is_none_or(|owner| !supervisor.topology.known.contains(&owner))
    {
        supervisor.state.l3_owner = Some(*name);
    }
    upsert_link(supervisor, name, id, mac, mtu, state);
    provision::configure_link(supervisor, name);
    dns::flush(supervisor);
}

/// Records a port that joined a bridge.
pub(crate) fn on_enslaved(
    supervisor: &mut Supervisor,
    port: &netmodel::Name,
    master: &netmodel::Name,
) {
    supervisor.topology.known.insert(*master);
    supervisor.topology.owners.insert(*port, *master);
    supervisor.topology.enslaved.insert(*port, *master);
    supervisor.state.l3_owner = Some(*master);
    provision::configure_master(supervisor, master);
    dns::flush(supervisor);
}

/// Records a port that left its bridge.
pub(crate) fn on_detached(supervisor: &mut Supervisor, port: &netmodel::Name) {
    supervisor.topology.enslaved.remove(port);
    supervisor.topology.owners.insert(*port, *port);
    dns::flush(supervisor);
}

fn upsert_link(
    supervisor: &mut Supervisor,
    name: &netmodel::Name,
    id: netmodel::LinkId,
    mac: mac::Mac,
    mtu: u32,
    state: netmodel::LinkState,
) {
    if let Some(link) = supervisor
        .topology
        .links
        .iter_mut()
        .find(|link| &link.name == name)
    {
        link.admin = state.admin();
        link.carrier = state.carrier();
        link.mtu = mtu;
        return;
    }

    supervisor.topology.links.push(netmodel::Link {
        name: *name,
        id,
        mac,
        mtu,
        admin: state.admin(),
        carrier: state.carrier(),
        kind: netmodel::LinkKind::Other,
        master: None,
        bond: None,
    });
}

#[cfg(test)]
mod tests {
    use super::on_link_ready;
    use crate::Supervisor;

    fn recorded_mtu(supervisor: &Supervisor, name: &netmodel::Name) -> u32 {
        supervisor
            .topology
            .links
            .iter()
            .find(|link| &link.name == name)
            .expect("link should be recorded")
            .mtu
    }

    #[test]
    fn on_link_ready_upserts_the_reported_mtu() {
        // ARRANGE
        let mut supervisor = Supervisor::new(netmodel::Config::default());
        let name = netmodel::Name::new("eth0").expect("valid name");

        // ACT
        on_link_ready(
            &mut supervisor,
            &name,
            netmodel::LinkId::new(2),
            mac::Mac::default(),
            9000,
            netmodel::LinkState::Up,
        );
        let created = recorded_mtu(&supervisor, &name);
        on_link_ready(
            &mut supervisor,
            &name,
            netmodel::LinkId::new(2),
            mac::Mac::default(),
            1400,
            netmodel::LinkState::Up,
        );
        let updated = recorded_mtu(&supervisor, &name);

        // ASSERT
        assert_eq!(created, 9000);
        assert_eq!(updated, 1400);
    }
}
