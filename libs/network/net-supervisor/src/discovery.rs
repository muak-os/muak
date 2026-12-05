//! Link inventory discovery, carrier probing, and provisioning kickoff.

use std::collections::HashSet;
use std::time::Instant;

use netmodel::{AdminState, CarrierState, Link, Name, Selector};

use crate::actions::Action;
use crate::{State, Supervisor, dns, links, provision, retry, topology};

/// Applies a full link inventory and re-elects the primary.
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
        .filter(|link| !link.is_virtual && link.is_ethernet())
        .cloned()
        .collect();

    if supervisor.state.is_operational() {
        refresh(supervisor, links, physical, journal);
        retry::succeeded(supervisor);
        dns::flush(supervisor);
        return;
    }

    let discovered = supervisor.links.is_empty() && !physical.is_empty();
    supervisor.links.clone_from(&physical);
    supervisor.physical = physical.iter().map(|link| link.name).collect();
    for link in &physical {
        supervisor.known.insert(link.name);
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
    supervisor.state.primary = None;
    supervisor.state.l3_owner = None;
    supervisor.state.backups.clear();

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

/// Applies carrier state and provisions the elected interfaces.
pub(crate) fn on_carriers(supervisor: &mut Supervisor, now: Instant, links: &[Link]) {
    if supervisor.state.is_operational() || supervisor.state.state == State::Uninitialized {
        return;
    }

    for link in &mut supervisor.links {
        if let Some(fresh) = links.iter().find(|fresh| fresh.index == link.index) {
            link.admin = fresh.admin;
            link.carrier = fresh.carrier;
        } else {
            link.admin = AdminState::Down;
            link.carrier = CarrierState::Unknown;
        }
    }

    if !usable(supervisor) {
        supervisor.state.ensure_degraded();
        retry::schedule(supervisor, now);
        dns::flush(supervisor);
        return;
    }

    let bond = topology::bond_name(supervisor);
    let Some(primary) = bond.or_else(|| Selector::primary(&supervisor.links).map(|link| link.name))
    else {
        supervisor.state.ensure_degraded();
        retry::schedule(supervisor, now);
        return;
    };
    let backups: Vec<Name> = if bond.is_some() {
        Vec::new()
    } else {
        Selector::backups(&supervisor.links, &primary)
            .iter()
            .map(|link| link.name)
            .collect()
    };
    supervisor.state.primary = Some(primary);
    supervisor.state.backups = backups;

    supervisor.state.ensure_operational();
    retry::clear(supervisor);
    dns::flush(supervisor);
    provision::provision_all(supervisor);
    supervisor.state.transition(State::Ready);
}

fn refresh(
    supervisor: &mut Supervisor,
    inventory: &[Link],
    physical: Vec<Link>,
    journal: &mut net_observe::journal::Journal,
) {
    let bonded = topology::bond_name(supervisor).is_some();
    let present: HashSet<Name> = physical.iter().map(|link| link.name).collect();
    let vanished: Vec<Name> = supervisor
        .physical
        .iter()
        .filter(|name| !present.contains(*name))
        .copied()
        .collect();
    for name in vanished {
        links::forget(supervisor, &name);
        supervisor.state.backups.retain(|backup| backup != &name);
    }

    for link in physical {
        let name = link.name;
        if let Some(existing) = supervisor.links.iter_mut().find(|entry| entry.name == name) {
            *existing = link;
            continue;
        }
        supervisor.links.push(link);
        if supervisor.physical.contains(&name) {
            continue;
        }
        supervisor.physical.insert(name);
        supervisor.known.insert(name);
        if !bonded
            && supervisor.state.primary.as_ref() != Some(&name)
            && !supervisor.state.backups.contains(&name)
        {
            supervisor.state.backups.push(name);
        }
    }

    links::observe_bonds(supervisor, inventory, journal);
}

fn usable(supervisor: &Supervisor) -> bool {
    let Some(bond) = topology::bond_name(supervisor) else {
        return supervisor.links.iter().any(Link::has_carrier);
    };
    let ports = topology::bond_ports(supervisor, &bond);

    supervisor
        .links
        .iter()
        .any(|link| ports.contains(&link.name) && link.has_carrier())
}
