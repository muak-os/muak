//! Link inventory discovery, carrier probing, and provisioning kickoff.

use std::collections::HashSet;
use std::time::Instant;

use netmodel::{AdminState, CarrierState, Link, LinkKind, Name};

use crate::actions::Action;
use crate::{State, Supervisor, dns, links, provision, retry, uplink};

/// Applies a full link inventory and re-resolves the uplink.
pub(crate) fn on_links(
    supervisor: &mut Supervisor,
    now: Instant,
    links: &[Link],
    journal: &mut net_observe::journal::Journal,
) {
    if supervisor.state.state == State::Uninitialized {
        return;
    }

    let physical: Vec<Link> = links
        .iter()
        .filter(|link| link.kind == LinkKind::Ethernet)
        .cloned()
        .collect();

    if supervisor.state.is_operational() {
        refresh(supervisor, now, links, physical, journal);
        if supervisor.state.is_operational() {
            retry::succeeded(supervisor);
        }
        dns::flush(supervisor);
        return;
    }

    let discovered = supervisor.topology.links.is_empty() && !physical.is_empty();
    supervisor.topology.links.clone_from(&physical);
    supervisor.topology.physical = physical.iter().map(|link| link.name).collect();
    for link in &physical {
        supervisor.topology.known.insert(link.name);
    }

    if discovered {
        journal.record(
            net_observe::Level::Info,
            net_observe::Event::LinksDiscovered {
                links: physical
                    .iter()
                    .map(net_observe::LinkSnapshot::from)
                    .collect(),
            },
        );
    }

    if supervisor.state.state == State::Degraded {
        supervisor.state.transition(State::Initializing);
    }
    supervisor.state.uplink = None;
    supervisor.state.l3_owner = None;

    if physical.is_empty() {
        supervisor.state.ensure_degraded();
        retry::schedule(supervisor, now);
        dns::flush(supervisor);
        return;
    }

    retry::succeeded(supervisor);
    for link in &physical {
        if link.is_admin_up() {
            continue;
        }
        supervisor
            .queue
            .push_back(Action::SetLinkUp { name: link.name });
    }
    supervisor.queue.push_back(Action::ProbeCarriers);
}

/// Applies carrier state and provisions the resolved uplink.
pub(crate) fn on_carriers(supervisor: &mut Supervisor, now: Instant, links: &[Link]) {
    if supervisor.state.is_operational() || supervisor.state.state == State::Uninitialized {
        return;
    }

    for link in &mut supervisor.topology.links {
        if let Some(fresh) = links.iter().find(|fresh| fresh.id == link.id) {
            link.admin = fresh.admin;
            link.carrier = fresh.carrier;
        } else {
            link.admin = AdminState::Down;
            link.carrier = CarrierState::Unknown;
        }
    }

    let Some(resolved) = uplink::resolve(supervisor) else {
        supervisor.state.ensure_degraded();
        retry::schedule(supervisor, now);
        dns::flush(supervisor);
        return;
    };
    if !uplink::has_carrier(supervisor, &resolved) {
        supervisor.state.ensure_degraded();
        retry::schedule(supervisor, now);
        dns::flush(supervisor);
        return;
    }
    supervisor.state.uplink = Some(resolved);

    supervisor.state.ensure_operational();
    retry::clear(supervisor);
    dns::flush(supervisor);
    provision::all(supervisor);
    supervisor.state.transition(State::Ready);
}

fn refresh(
    supervisor: &mut Supervisor,
    now: Instant,
    inventory: &[Link],
    physical: Vec<Link>,
    journal: &mut net_observe::journal::Journal,
) {
    let present: HashSet<Name> = physical.iter().map(|link| link.name).collect();
    let vanished: Vec<Name> = supervisor
        .topology
        .physical
        .iter()
        .filter(|name| !present.contains(*name))
        .copied()
        .collect();
    for name in vanished {
        links::forget(supervisor, &name);
    }

    for link in physical {
        let name = link.name;
        if let Some(existing) = supervisor
            .topology
            .links
            .iter_mut()
            .find(|entry| entry.name == name)
        {
            *existing = link;
            continue;
        }
        supervisor.topology.links.push(link);
        if supervisor.topology.physical.contains(&name) {
            continue;
        }
        supervisor.topology.physical.insert(name);
        supervisor.topology.known.insert(name);
    }

    let resolved = uplink::resolve(supervisor);
    if resolved != supervisor.state.uplink {
        supervisor.state.uplink = resolved;
        supervisor.state.ensure_degraded();
        retry::schedule(supervisor, now);
    }

    links::observe_bonds(supervisor, inventory, journal);
}
