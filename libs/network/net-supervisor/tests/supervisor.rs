//! Supervisor policy tests driving the sans-io state machine.

#![cfg(test)]

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use core::time::Duration;
use std::io;
use std::time::Instant;

use mac::Mac;
use net_supervisor::{Command, Effect, EffectKind, Input, State, Step, Supervisor};
use netmodel::{
    BridgeConfig, Config, InterfaceConfig, InterfaceKind, Link, LinkId, LinkKind, LinkSpec,
    LinkState, Name, VlanConfig, VlanId,
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    Discover,
    Probe,
    SetLinkUp(Name),
    Configure {
        name: Name,
        v4: bool,
        v6: bool,
    },
    Reconcile(Name),
    Link {
        name: Name,
        spec: LinkSpec,
    },
    Enslave {
        port: Name,
        master: Name,
    },
    Detach(Name),
    Shutdown(Name),
    Publish,
    Resolver {
        v4: Vec<Ipv4Addr>,
        v6: Vec<Ipv6Addr>,
    },
}

fn name(value: &str) -> Name {
    Name::new(value).expect("valid name")
}

fn kind(label: &str) -> LinkKind {
    if label == "lo" {
        return LinkKind::Loopback;
    }
    if label.starts_with("wlan") || label.starts_with("wlp") {
        return LinkKind::Wireless;
    }
    if label.starts_with("eth")
        || label.starts_with("enp")
        || label.starts_with("ens")
        || label.starts_with("eno")
        || label.starts_with("end")
    {
        return LinkKind::Ethernet;
    }

    LinkKind::Other
}

fn link(label: &str, id: u32, state: LinkState) -> Link {
    Link {
        name: name(label),
        id: LinkId::new(id),
        mac: Mac::default(),
        mtu: 1500,
        admin: state.admin(),
        carrier: state.carrier(),
        kind: kind(label),
        master: None,
        bond: None,
    }
}

fn bond_active_inventory(active: Option<LinkId>) -> [Link; 3] {
    [
        link("eno1", 2, LinkState::Up),
        link("eno2", 3, LinkState::Up),
        Link {
            kind: LinkKind::Bond,
            bond: Some(netmodel::bond::State { active }),
            ..link("bond0", 4, LinkState::Up)
        },
    ]
}

fn bond_changes(observations: &[net_observe::Observation]) -> Vec<(Name, Option<Name>)> {
    observations
        .iter()
        .filter_map(|observation| {
            let net_observe::Event::BondActivePortChanged { bond, active } = observation.event
            else {
                return None;
            };
            Some((bond, active))
        })
        .collect()
}

fn ethernet(label: &str, dhcp: bool) -> InterfaceConfig {
    InterfaceConfig {
        name: name(label),
        kind: InterfaceKind::Ethernet,
        ipv4: Some(netmodel::Ipv4Config {
            dhcp,
            ..netmodel::Ipv4Config::default()
        }),
        ipv6: None,
        bridge: None,
        vlan: None,
        bond: None,
    }
}

fn dual_ethernet() -> InterfaceConfig {
    InterfaceConfig {
        name: name("auto"),
        kind: InterfaceKind::Ethernet,
        ipv4: Some(netmodel::Ipv4Config::default()),
        ipv6: Some(netmodel::Ipv6Config::default()),
        bridge: None,
        vlan: None,
        bond: None,
    }
}

fn bridge() -> InterfaceConfig {
    InterfaceConfig {
        name: name("br0"),
        kind: InterfaceKind::Bridge,
        ipv4: Some(netmodel::Ipv4Config {
            addresses: vec![(Ipv4Addr::new(10, 0, 0, 2), 24)],
            ..netmodel::Ipv4Config::default()
        }),
        ipv6: None,
        bridge: Some(BridgeConfig {
            port: vec![name("auto")],
            stp: false,
        }),
        vlan: None,
        bond: None,
    }
}

fn bridge_on(port: &str) -> InterfaceConfig {
    InterfaceConfig {
        name: name("br0"),
        kind: InterfaceKind::Bridge,
        ipv4: Some(netmodel::Ipv4Config {
            addresses: vec![(Ipv4Addr::new(10, 0, 0, 2), 24)],
            ..netmodel::Ipv4Config::default()
        }),
        ipv6: None,
        bridge: Some(BridgeConfig {
            port: vec![name(port)],
            stp: false,
        }),
        vlan: None,
        bond: None,
    }
}

fn unconfigured_bridge_on(port: &str) -> InterfaceConfig {
    InterfaceConfig {
        name: name("br0"),
        kind: InterfaceKind::Bridge,
        ipv4: None,
        ipv6: None,
        bridge: Some(BridgeConfig {
            port: vec![name(port)],
            stp: false,
        }),
        vlan: None,
        bond: None,
    }
}

fn vlan(label: &str, parent: &str, id: u16) -> InterfaceConfig {
    InterfaceConfig {
        name: name(label),
        kind: InterfaceKind::Vlan,
        ipv4: Some(netmodel::Ipv4Config {
            addresses: vec![(Ipv4Addr::new(10, 0, 100, 2), 24)],
            ..netmodel::Ipv4Config::default()
        }),
        ipv6: None,
        bridge: None,
        vlan: Some(VlanConfig {
            parent: name(parent),
            id: VlanId::try_from(id).expect("valid vlan id"),
        }),
        bond: None,
    }
}

fn bond(label: &str, ports: &[&str], mode: netmodel::bond::Mode) -> InterfaceConfig {
    InterfaceConfig {
        name: name(label),
        kind: InterfaceKind::Bond,
        ipv4: Some(netmodel::Ipv4Config {
            addresses: vec![(Ipv4Addr::new(10, 0, 0, 2), 24)],
            ..netmodel::Ipv4Config::default()
        }),
        ipv6: None,
        bridge: None,
        vlan: None,
        bond: Some(netmodel::bond::Config {
            port: ports.iter().map(|port| name(port)).collect(),
            mode,
            ..netmodel::bond::Config::default()
        }),
    }
}

fn bond_spec(mode: netmodel::bond::Mode) -> LinkSpec {
    LinkSpec::Bond {
        options: netmodel::bond::Options {
            mode,
            ..netmodel::bond::Options::default()
        },
    }
}

fn config(interfaces: Vec<InterfaceConfig>) -> Config {
    Config {
        ipv6: true,
        dns: vec![IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9))],
        interfaces,
    }
}

fn configured(link_state: LinkState) -> iface::Snapshot {
    iface::Snapshot {
        link: link_state,
        v4: Some(iface::V4View::Static(
            ip_static::View::new(Ipv4Addr::new(10, 0, 0, 2), 24, None, &[])
                .expect("view within capacity"),
        )),
        v4_state: netmodel::MethodState::Bound,
        v6: None,
        v6_state: netmodel::MethodState::Stopped,
        notices: Vec::new(),
    }
}

fn acquiring(link_state: LinkState) -> iface::Snapshot {
    iface::Snapshot {
        link: link_state,
        v4: Some(iface::V4View::Static(
            ip_static::View::new(Ipv4Addr::new(10, 0, 0, 2), 24, None, &[])
                .expect("view within capacity"),
        )),
        v4_state: netmodel::MethodState::Acquiring,
        v6: None,
        v6_state: netmodel::MethodState::Stopped,
        notices: Vec::new(),
    }
}

fn failed() -> iface::Snapshot {
    iface::Snapshot {
        link: LinkState::Down,
        v4: None,
        v4_state: netmodel::MethodState::Degraded,
        v6: None,
        v6_state: netmodel::MethodState::Stopped,
        notices: Vec::new(),
    }
}

fn describe(effect: &Effect<'_>) -> Seen {
    match *effect {
        Effect::Discover => Seen::Discover,
        Effect::ProbeCarriers => Seen::Probe,
        Effect::SetLinkUp { name } => Seen::SetLinkUp(name),
        Effect::ConfigureInterface { name, v4, v6 } => Seen::Configure {
            name,
            v4: v4.is_some(),
            v6: v6.is_some(),
        },
        Effect::ReconcileInterface { name } => Seen::Reconcile(name),
        Effect::EnsureLink { name, spec } => Seen::Link { name, spec },
        Effect::Enslave { port, master } => Seen::Enslave { port, master },
        Effect::Detach { port } => Seen::Detach(port),
        Effect::ShutdownInterface { name } => Seen::Shutdown(name),
        Effect::Publish => Seen::Publish,
        Effect::WriteResolver { v4, v6 } => Seen::Resolver {
            v4: v4.to_vec(),
            v6: v6.to_vec(),
        },
    }
}

fn consume(supervisor: &mut Supervisor, now: Instant, input: Input<'_>) -> Option<Seen> {
    let mut journal = net_observe::journal::Journal::new();
    match supervisor.step(now, input, &mut journal) {
        Step::Effect(effect) => Some(describe(&effect)),
        Step::Wait => None,
    }
}

fn count(
    observations: &[net_observe::Observation],
    predicate: impl Fn(&net_observe::Event) -> bool,
) -> usize {
    observations
        .iter()
        .filter(|observation| predicate(&observation.event))
        .count()
}

fn transitions(
    observations: &[net_observe::Observation],
) -> Vec<(net_observe::SupervisorState, net_observe::SupervisorState)> {
    observations
        .iter()
        .filter_map(|observation| {
            let net_observe::Event::StateChanged { from, to } = observation.event else {
                return None;
            };
            Some((from, to))
        })
        .collect()
}

fn observed(
    supervisor: &mut Supervisor,
    now: Instant,
    input: Input<'_>,
) -> Vec<net_observe::Observation> {
    let mut journal = net_observe::journal::Journal::new();
    let _unused = supervisor.step(now, input, &mut journal);

    journal.drain().collect()
}

fn run(supervisor: &mut Supervisor, now: Instant, input: Input<'_>) -> Vec<Seen> {
    let mut seen = Vec::new();
    if let Some(effect) = consume(supervisor, now, input) {
        seen.push(effect);
    }
    while let Some(effect) = consume(supervisor, now, Input::Poll) {
        seen.push(effect);
    }

    seen
}

fn boot(interfaces: Vec<InterfaceConfig>, links: &[Link], probe: &[Link]) -> Supervisor {
    let mut supervisor = Supervisor::new(config(interfaces));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(links));
    run(&mut supervisor, now, Input::Carriers(probe));

    supervisor
}

#[test]
fn new_starts_uninitialized_and_idles() {
    // ARRANGE
    let supervisor = Supervisor::new(Config::default());
    let now = Instant::now();

    // ACT
    let status = supervisor.status();

    // ASSERT
    assert_eq!(status.state, State::Uninitialized);
    assert!(supervisor.next_wake(now).is_none());
}

#[test]
fn initialize_discovers_then_probes_then_provisions() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = Supervisor::new(config(vec![bridge(), ethernet("auto", true)]));
    let now = Instant::now();

    // ACT
    let discover = run(&mut supervisor, now, Input::Command(Command::Initialize));
    let probe = run(&mut supervisor, now, Input::Links(&links));
    let provision = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    assert_eq!(discover.first(), Some(&Seen::Discover));
    assert_eq!(probe, vec![Seen::Probe]);
    assert_eq!(supervisor.status().uplink, Some(name("eth0")));
    assert_eq!(supervisor.status().state, State::Operational);
    assert_eq!(supervisor.status().owner, Some(name("eth0")));
    assert_eq!(
        provision.first(),
        Some(&Seen::Resolver {
            v4: vec![Ipv4Addr::new(9, 9, 9, 9)],
            v6: Vec::new(),
        })
    );
    assert!(provision.contains(&Seen::Link {
        name: name("br0"),
        spec: LinkSpec::Bridge { stp: false },
    }));
    assert!(provision.contains(&Seen::Enslave {
        port: name("eth0"),
        master: name("br0"),
    }));
    assert!(!provision.iter().any(
        |seen| matches!(seen, Seen::Configure { name: target, .. } if target == &name("br0"))
    ));
    assert!(provision.contains(&Seen::Publish));

    // ACT
    let confirmed = run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().owner, Some(name("br0")));
    assert!(confirmed.iter().any(
        |seen| matches!(seen, Seen::Configure { name: target, .. } if target == &name("br0"))
    ));
}

#[test]
fn missing_link_in_carrier_probe_degrades_without_an_uplink() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(vec![ethernet("auto", true)]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(
        &mut supervisor,
        now,
        Input::Links(&[link("eth0", 2, LinkState::Up)]),
    );

    // ACT
    run(&mut supervisor, now, Input::Carriers(&[]));

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
    assert_eq!(supervisor.status().uplink, None);
}

#[test]
fn no_physical_links_degrades() {
    // ARRANGE
    let virtual_link = Link {
        kind: LinkKind::Virtual,
        ..link("veth0", 4, LinkState::Up)
    };
    let mut supervisor = Supervisor::new(config(Vec::new()));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));

    // ACT
    let seen = run(&mut supervisor, now, Input::Links(&[virtual_link]));

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
    assert!(
        !seen
            .iter()
            .any(|effect| matches!(effect, Seen::Probe | Seen::SetLinkUp(_)))
    );
}

#[test]
fn down_links_are_activated_before_the_carrier_probe() {
    // ARRANGE
    let links = [
        link("eth0", 2, LinkState::Down),
        link("eth1", 3, LinkState::Down),
    ];
    let mut supervisor = Supervisor::new(config(vec![ethernet("auto", true)]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));

    // ACT
    let seen = run(&mut supervisor, now, Input::Links(&links));
    let provisioned = run(
        &mut supervisor,
        now,
        Input::Carriers(&[
            link("eth0", 2, LinkState::Up),
            link("eth1", 3, LinkState::Down),
        ]),
    );

    // ASSERT
    assert_eq!(
        seen,
        vec![
            Seen::SetLinkUp(name("eth0")),
            Seen::SetLinkUp(name("eth1")),
            Seen::Probe,
        ]
    );
    assert_eq!(supervisor.status().state, State::Operational);
    assert_eq!(supervisor.status().uplink, Some(name("eth0")));
    assert!(provisioned.contains(&Seen::Configure {
        name: name("eth0"),
        v4: true,
        v6: false,
    }));
}

#[test]
fn degraded_link_event_up_requeues_discovery() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Down)];
    let mut supervisor = Supervisor::new(config(vec![ethernet("auto", true)]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));
    let degraded = run(
        &mut supervisor,
        now,
        Input::Carriers(&[link("eth0", 2, LinkState::NoCarrier)]),
    );

    // ACT
    let seen = run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Up {
            name: name("eth0"),
            id: LinkId::new(2),
        }),
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
    assert!(supervisor.status().uplink.is_none());
    assert!(!degraded.iter().any(|effect| matches!(
        effect,
        Seen::Configure { .. } | Seen::Link { .. } | Seen::Enslave { .. }
    )));
    assert_eq!(seen.first(), Some(&Seen::Discover));
}

#[test]
fn set_link_up_failure_degrades_and_retries() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(Vec::new()));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));

    // ACT
    run(
        &mut supervisor,
        now,
        Input::EffectFailed {
            kind: EffectKind::SetLinkUp,
            error: io::Error::other("boom"),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
    let retry = supervisor.next_wake(now).expect("retry scheduled");
    assert_eq!(
        retry,
        now.checked_add(Duration::from_secs(1))
            .expect("retry deadline")
    );
    assert!(
        retry
            < now
                .checked_add(Duration::from_secs(30))
                .expect("reconcile deadline")
    );
}

#[test]
fn no_carrier_degrades_without_provisioning() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::NoCarrier)];
    let mut supervisor = Supervisor::new(config(vec![bridge(), ethernet("auto", true)]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    let inventory = run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(
        &mut supervisor,
        now,
        Input::Carriers(&[link("eth0", 2, LinkState::NoCarrier)]),
    );

    // ASSERT
    assert_eq!(inventory, vec![Seen::Probe]);
    assert_eq!(supervisor.status().state, State::Degraded);
    assert!(!seen.iter().any(|effect| matches!(
        effect,
        Seen::Link { .. } | Seen::Enslave { .. } | Seen::Configure { .. }
    )));
}

#[test]
fn admin_down_carriers_degrade_without_provisioning() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Down)];
    let mut supervisor = Supervisor::new(config(vec![bridge(), ethernet("auto", true)]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(
        &mut supervisor,
        now,
        Input::Carriers(&[link("eth0", 2, LinkState::Down)]),
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
    assert!(!seen.iter().any(|effect| matches!(
        effect,
        Seen::Link { .. } | Seen::Enslave { .. } | Seen::Configure { .. }
    )));
}

#[test]
fn dormant_carriers_degrade_without_provisioning() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Dormant)];
    let mut supervisor = Supervisor::new(config(vec![bridge(), ethernet("auto", true)]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(
        &mut supervisor,
        now,
        Input::Carriers(&[link("eth0", 2, LinkState::Dormant)]),
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
    assert!(!seen.iter().any(|effect| matches!(
        effect,
        Seen::Link { .. } | Seen::Enslave { .. } | Seen::Configure { .. }
    )));
}

#[test]
fn ethernet_addresses_go_to_the_bridge_owner() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = Supervisor::new(config(vec![bridge(), ethernet("auto", true)]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    run(&mut supervisor, now, Input::Carriers(&links));
    let seen = run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );

    // ASSERT
    assert!(seen.contains(&Seen::Configure {
        name: name("br0"),
        v4: true,
        v6: false,
    }));
}

#[test]
fn active_bridge_owner_reconciles_when_configured() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![bridge(), ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    let first = run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("br0"),
            snapshot: &configured(LinkState::Up),
        },
    );

    // ACT
    let second = run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );

    // ASSERT
    assert!(first.contains(&Seen::Configure {
        name: name("br0"),
        v4: true,
        v6: false,
    }));
    assert!(second.contains(&Seen::Reconcile(name("br0"))));
    assert!(!second.iter().any(
        |effect| matches!(effect, Seen::Configure { name: target, .. } if target == &name("br0"))
    ));
}

#[test]
fn late_link_added_after_ready_keeps_ready_bridge_uplink() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![bridge(), ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0"),
            id: LinkId::new(5),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );
    run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("br0"),
            snapshot: &configured(LinkState::Up),
        },
    );
    assert_eq!(supervisor.status().state, State::Ready);
    assert_eq!(supervisor.status().uplink, Some(name("eth0")));

    // ACT
    let eth_added = run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Added {
            name: name("eth0"),
            id: LinkId::new(2),
            mac: Mac::default(),
        }),
    );
    let observations = observed(&mut supervisor, now, Input::Links(&links));
    let effects = run(&mut supervisor, now, Input::Poll);
    let bridge_added = run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Added {
            name: name("br0"),
            id: LinkId::new(5),
            mac: Mac::default(),
        }),
    );
    let full = [
        link("eth0", 2, LinkState::Up),
        Link {
            kind: LinkKind::Bridge,
            ..link("br0", 5, LinkState::Up)
        },
    ];
    let bridge_observations = observed(&mut supervisor, now, Input::Links(&full));
    let bridge_effects = run(&mut supervisor, now, Input::Poll);

    // ASSERT
    assert_eq!(eth_added.first(), Some(&Seen::Discover));
    assert_eq!(bridge_added.first(), Some(&Seen::Discover));
    assert_eq!(transitions(&observations), Vec::new());
    assert_eq!(transitions(&bridge_observations), Vec::new());
    assert_eq!(supervisor.status().state, State::Ready);
    assert_eq!(supervisor.status().uplink, Some(name("eth0")));
    let drained: Vec<Seen> = effects.into_iter().chain(bridge_effects).collect();
    assert!(!drained.iter().any(|effect| matches!(
        effect,
        Seen::Configure { name: target, .. } if target == &name("br0")
    )));
    assert!(!drained.iter().any(|effect| matches!(
        effect,
        Seen::Link { .. } | Seen::Enslave { .. } | Seen::Probe
    )));
}

#[test]
fn repeat_provisioning_reconciles_an_active_interface() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth0"),
            snapshot: &configured(LinkState::Up),
        },
    );
    assert_eq!(supervisor.status().state, State::Ready);
    run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Down {
            name: name("eth0"),
            id: LinkId::new(2),
        }),
    );
    assert_eq!(supervisor.status().state, State::Degraded);

    // ACT
    let seen = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    assert_eq!(supervisor.status().state, State::Operational);
    assert!(seen.contains(&Seen::Reconcile(name("eth0"))));
    assert!(!seen.iter().any(|effect| matches!(
        effect,
        Seen::Configure { name: target, .. } if target == &name("eth0")
    )));
}

#[test]
fn carrier_probe_without_snapshot_is_operational_not_ready() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = Supervisor::new(config(vec![ethernet("auto", true)]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    assert_eq!(supervisor.status().state, State::Operational);
    assert_ne!(supervisor.status().state, State::Ready);
}

#[test]
fn configured_snapshot_with_carrier_reaches_ready() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    assert_eq!(supervisor.status().state, State::Operational);

    // ACT
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth0"),
            snapshot: &configured(LinkState::Up),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Ready);
}

#[test]
fn vlan_with_the_only_configuration_reaches_ready() {
    // ARRANGE
    let links = [
        Link {
            kind: LinkKind::Bridge,
            ..link("br0", 5, LinkState::Up)
        },
        Link {
            master: Some(LinkId::new(5)),
            ..link("eth0", 2, LinkState::Up)
        },
    ];
    let mut supervisor = Supervisor::new(config(vec![
        unconfigured_bridge_on("auto"),
        vlan("br0.100", "br0", 100),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));
    run(&mut supervisor, now, Input::Carriers(&links));
    run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );
    assert_eq!(supervisor.status().state, State::Operational);
    assert_eq!(supervisor.status().owner, Some(name("br0")));

    // ACT
    let observations = observed(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("br0.100"),
            snapshot: &configured(LinkState::Up),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Ready);
    assert_eq!(supervisor.status().owner, Some(name("br0")));
    assert!(transitions(&observations).contains(&(
        net_observe::SupervisorState::Operational,
        net_observe::SupervisorState::Ready,
    )));
}

#[test]
fn unconfigured_interface_snapshot_stays_operational() {
    // ARRANGE
    let links = [
        link("eth0", 2, LinkState::Up),
        link("eth1", 3, LinkState::Up),
    ];
    let mut supervisor = boot(vec![ethernet("eth0", true)], &links, &links);
    let now = Instant::now();
    assert_eq!(supervisor.status().state, State::Operational);

    // ACT
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth1"),
            snapshot: &configured(LinkState::Up),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Operational);
}

#[test]
fn acquiring_owner_snapshot_stays_operational() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    assert_eq!(supervisor.status().state, State::Operational);

    // ACT
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth0"),
            snapshot: &acquiring(LinkState::Up),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Operational);
}

#[test]
fn configured_snapshot_without_carrier_degrades() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &links, &links);
    let now = Instant::now();

    // ACT
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth0"),
            snapshot: &configured(LinkState::NoCarrier),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
}

#[test]
fn configured_owner_recovers_ready() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Down {
            name: name("eth0"),
            id: LinkId::new(2),
        }),
    );
    assert_eq!(supervisor.status().state, State::Degraded);

    // ACT
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth0"),
            snapshot: &configured(LinkState::Up),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Ready);
}

#[test]
fn timer_reconciles_only_when_due() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![bridge(), ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    let due = now + Duration::from_secs(30);
    run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("br0"),
            snapshot: &configured(LinkState::Up),
        },
    );

    // ACT
    let before_due = run(&mut supervisor, now, Input::Timer);
    let due_effects = run(&mut supervisor, due, Input::Timer);

    // ASSERT
    assert_eq!(
        before_due.len(),
        0,
        "timer before the deadline must be ignored"
    );
    assert!(due_effects.contains(&Seen::Link {
        name: name("br0"),
        spec: LinkSpec::Bridge { stp: false },
    }));
    assert!(due_effects.contains(&Seen::Reconcile(name("br0"))));
}

#[test]
fn timer_reconciles_a_detached_bridge() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![bridge(), ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    let due = now + Duration::from_secs(30);
    run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("br0"),
            snapshot: &configured(LinkState::Up),
        },
    );
    run(&mut supervisor, now, Input::Detached { port: name("eth0") });

    // ACT
    let before_due = run(&mut supervisor, now, Input::Timer);
    let due_effects = run(&mut supervisor, due, Input::Timer);

    // ASSERT
    assert!(
        before_due.is_empty(),
        "timer before the deadline must be ignored"
    );
    assert!(due_effects.contains(&Seen::Enslave {
        port: name("eth0"),
        master: name("br0"),
    }));
    assert_eq!(
        supervisor.next_wake(due),
        due.checked_add(Duration::from_secs(30))
    );
}

#[test]
fn reconcile_heals_without_requeuing_a_satisfied_bridge() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![bridge(), ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0"),
            id: LinkId::new(5),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );
    run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("br0"),
            snapshot: &configured(LinkState::Up),
        },
    );

    // ACT
    let seen = run(&mut supervisor, now, Input::Command(Command::Reconcile));

    // ASSERT
    assert!(
        !seen
            .iter()
            .any(|effect| matches!(effect, Seen::Link { .. } | Seen::Enslave { .. }))
    );
    assert!(seen.contains(&Seen::Reconcile(name("br0"))));
}

#[test]
fn satisfied_reconcile_journals_no_operator_observations() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![bridge(), ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0"),
            id: LinkId::new(5),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );
    run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("br0"),
            snapshot: &configured(LinkState::Up),
        },
    );

    // ACT
    let mut journal = net_observe::journal::Journal::new();
    let step = supervisor.step(now, Input::Command(Command::Reconcile), &mut journal);
    let observations: Vec<net_observe::Observation> = journal.drain().collect();

    // ASSERT
    assert!(
        matches!(step, Step::Effect(Effect::ReconcileInterface { .. })),
        "a satisfied reconcile must still emit the reconcile effect"
    );
    assert!(
        observations
            .iter()
            .all(|observation| observation.level == net_observe::Level::Debug),
        "a satisfied reconcile must not journal operator-level observations"
    );
}

#[test]
fn reconcile_enslaves_again_after_detach() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![bridge(), ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("br0"),
            snapshot: &configured(LinkState::Up),
        },
    );
    run(&mut supervisor, now, Input::Detached { port: name("eth0") });

    // ACT
    let seen = run(&mut supervisor, now, Input::Command(Command::Reconcile));

    // ASSERT
    assert!(seen.contains(&Seen::Enslave {
        port: name("eth0"),
        master: name("br0"),
    }));
}

#[test]
fn reconcile_configures_an_owner_that_lost_its_methods() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &links, &links);
    let now = Instant::now();

    // ACT
    let seen = run(&mut supervisor, now, Input::Command(Command::Reconcile));

    // ASSERT
    assert!(seen.contains(&Seen::Configure {
        name: name("eth0"),
        v4: true,
        v6: false,
    }));
}

#[test]
fn interface_families_follow_supervisor_features() {
    // ARRANGE
    let dual = dual_ethernet();

    // ACT
    let families = dual.families();

    // ASSERT
    assert_eq!(families.v4.is_some(), cfg!(feature = "ipv4"));
    assert_eq!(families.v6.is_some(), cfg!(feature = "ipv6"));
    assert_eq!(
        families.is_empty(),
        !cfg!(any(feature = "ipv4", feature = "ipv6"))
    );
}

#[cfg(any(feature = "ipv4", feature = "ipv6"))]
#[test]
fn configure_renders_only_enabled_families() {
    // ARRANGE
    let dual = dual_ethernet();
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![dual], &links, &links);
    let now = Instant::now();

    // ACT
    let seen = run(&mut supervisor, now, Input::Command(Command::Reconcile));

    // ASSERT
    let families = seen.iter().find_map(|effect| match *effect {
        Seen::Configure { v4, v6, .. } => Some((v4, v6)),
        Seen::Discover
        | Seen::Probe
        | Seen::SetLinkUp(_)
        | Seen::Reconcile(_)
        | Seen::Link { .. }
        | Seen::Enslave { .. }
        | Seen::Detach(_)
        | Seen::Shutdown(_)
        | Seen::Publish
        | Seen::Resolver { .. } => None,
    });
    assert_eq!(
        families,
        Some((cfg!(feature = "ipv4"), cfg!(feature = "ipv6")))
    );
}

#[cfg(not(any(feature = "ipv4", feature = "ipv6")))]
#[test]
fn reconcile_skips_configure_without_enabled_families() {
    // ARRANGE
    let dual = dual_ethernet();
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![dual], &links, &links);
    let now = Instant::now();

    // ACT
    let seen = run(&mut supervisor, now, Input::Command(Command::Reconcile));

    // ASSERT
    assert!(
        !seen
            .iter()
            .any(|effect| matches!(effect, Seen::Configure { .. }))
    );
    assert!(
        !seen
            .iter()
            .any(|effect| matches!(effect, Seen::Reconcile(_)))
    );
}

#[cfg(feature = "ipv6")]
#[test]
fn reconcile_renders_ipv6_only_interface() {
    // ARRANGE
    let ipv6_only = InterfaceConfig {
        name: name("auto"),
        kind: InterfaceKind::Ethernet,
        ipv4: None,
        ipv6: Some(netmodel::Ipv6Config {
            autoconf: true,
            ..netmodel::Ipv6Config::default()
        }),
        bridge: None,
        vlan: None,
        bond: None,
    };
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ipv6_only], &links, &links);
    let now = Instant::now();

    // ACT
    let seen = run(&mut supervisor, now, Input::Command(Command::Reconcile));

    // ASSERT
    assert!(seen.contains(&Seen::Configure {
        name: name("eth0"),
        v4: false,
        v6: true,
    }));
}

#[test]
fn shutdown_queues_every_known_interface_and_resets() {
    // ARRANGE
    let links = [
        link("eth0", 2, LinkState::Up),
        link("eth1", 3, LinkState::Up),
    ];
    let mut supervisor = boot(vec![bridge(), ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::Carriers(&[
            link("eth0", 2, LinkState::Up),
            link("eth1", 3, LinkState::Up),
        ]),
    );

    // ACT
    let seen = run(&mut supervisor, now, Input::Command(Command::Shutdown));

    // ASSERT
    assert!(seen.contains(&Seen::Shutdown(name("eth0"))));
    assert!(seen.contains(&Seen::Shutdown(name("eth1"))));
    assert_eq!(supervisor.status().state, State::Uninitialized);
    assert!(supervisor.status().uplink.is_none());
    assert!(supervisor.next_wake(now).is_none());
}

#[test]
fn effect_failure_degrades_during_initialization() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(Vec::new()));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));

    // ACT
    run(
        &mut supervisor,
        now,
        Input::EffectFailed {
            kind: EffectKind::Discover,
            error: io::Error::other("boom"),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
}

#[test]
fn effect_failure_keeps_running_when_provisioned() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth0"),
            snapshot: &configured(LinkState::Up),
        },
    );
    assert_eq!(supervisor.status().state, State::Ready);

    // ACT
    run(
        &mut supervisor,
        now,
        Input::EffectFailed {
            kind: EffectKind::ConfigureInterface,
            error: io::Error::other("boom"),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Ready);
}

#[test]
fn link_events_are_counted() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(Vec::new()));
    let now = Instant::now();

    // ACT
    run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Down {
            name: name("eth0"),
            id: LinkId::new(2),
        }),
    );

    // ASSERT
    assert_eq!(supervisor.status().processed_events, 1);
}

#[test]
fn link_ready_registers_the_link() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(Vec::new()));
    let now = Instant::now();

    // ACT
    run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0"),
            id: LinkId::new(5),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().owner, Some(name("br0")));
}

#[test]
fn added_link_is_queued_for_discovery() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(Vec::new()));
    let now = Instant::now();

    // ACT
    let seen = run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Added {
            name: name("eth0"),
            id: LinkId::new(2),
            mac: Mac::default(),
        }),
    );

    // ASSERT
    assert_eq!(seen.first(), Some(&Seen::Discover));
    assert_eq!(supervisor.status().uplink, None);
}

#[test]
fn next_wake_reports_queue_and_reconcile_deadline() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(Vec::new()));
    let now = Instant::now();

    // ACT
    let idle = supervisor.next_wake(now);
    let first = consume(&mut supervisor, now, Input::Command(Command::Initialize));
    let queued = supervisor.next_wake(now);
    run(&mut supervisor, now, Input::Poll);
    let deadline = supervisor.next_wake(now);

    // ASSERT
    assert!(idle.is_none());
    assert_eq!(first, Some(Seen::Discover));
    assert_eq!(queued, Some(now));
    assert_eq!(deadline, now.checked_add(Duration::from_secs(30)));
}

#[test]
fn loopback_up_and_no_carrier_degrades() {
    // ARRANGE
    let links = [
        link("lo", 1, LinkState::Up),
        link("eth0", 2, LinkState::NoCarrier),
    ];
    let mut supervisor = Supervisor::new(config(vec![ethernet("auto", true)]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(
        &mut supervisor,
        now,
        Input::Carriers(&[
            link("lo", 1, LinkState::Up),
            link("eth0", 2, LinkState::NoCarrier),
        ]),
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
    assert_ne!(supervisor.status().uplink, Some(name("lo")));
    assert!(
        !seen
            .iter()
            .any(|effect| matches!(effect, Seen::Configure { .. }))
    );
}

#[test]
fn existing_bridge_inventory_reaches_ready_after_feedback() {
    // ARRANGE
    let links = [
        Link {
            kind: LinkKind::Bridge,
            ..link("br0", 5, LinkState::Up)
        },
        Link {
            master: Some(LinkId::new(5)),
            ..link("eth0", 2, LinkState::Up)
        },
    ];
    let mut supervisor = Supervisor::new(config(vec![bridge(), ethernet("auto", true)]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));
    run(&mut supervisor, now, Input::Carriers(&links));
    assert_eq!(supervisor.status().state, State::Operational);
    assert_eq!(supervisor.status().uplink, Some(name("eth0")));

    // ACT
    let seen = run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("br0"),
            snapshot: &configured(LinkState::Up),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Ready);
    assert_eq!(supervisor.status().owner, Some(name("br0")));
    assert!(seen.contains(&Seen::Configure {
        name: name("br0"),
        v4: true,
        v6: false,
    }));
}

#[test]
fn failed_ensure_link_keeps_the_uplink_as_owner() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = Supervisor::new(config(vec![bridge()]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));
    let provisioned = run(&mut supervisor, now, Input::Carriers(&links));
    assert!(provisioned.contains(&Seen::Link {
        name: name("br0"),
        spec: LinkSpec::Bridge { stp: false },
    }));

    // ACT
    run(
        &mut supervisor,
        now,
        Input::EffectFailed {
            kind: EffectKind::EnsureLink,
            error: io::Error::other("boom"),
        },
    );
    let reconciled = run(&mut supervisor, now, Input::Command(Command::Reconcile));

    // ASSERT
    assert_eq!(supervisor.status().owner, Some(name("eth0")));
    assert!(!provisioned.iter().any(
        |seen| matches!(seen, Seen::Configure { name: target, .. } if target == &name("br0"))
    ));
    assert!(!reconciled.iter().any(
        |seen| matches!(seen, Seen::Configure { name: target, .. } if target == &name("br0"))
    ));
}

#[test]
fn deleted_unknown_link_does_not_shutdown() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &links, &links);
    let now = Instant::now();

    // ACT
    let seen = run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Deleted {
            name: name("ghost0"),
            id: LinkId::new(9),
        }),
    );

    // ASSERT
    assert!(
        !seen
            .iter()
            .any(|effect| matches!(effect, Seen::Shutdown(_)))
    );
    assert_eq!(supervisor.status().uplink, Some(name("eth0")));
}

#[test]
fn failed_discovery_retries_with_backoff_and_success_clears_it() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(Vec::new()));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(
        &mut supervisor,
        now,
        Input::EffectFailed {
            kind: EffectKind::Discover,
            error: io::Error::other("boom"),
        },
    );
    let first = supervisor.next_wake(now);

    // ACT
    let early = run(&mut supervisor, now, Input::Timer);
    let due = run(&mut supervisor, now + Duration::from_secs(1), Input::Timer);

    // ASSERT
    assert_eq!(first, now.checked_add(Duration::from_secs(1)));
    assert_eq!(early, Vec::new());
    assert_eq!(due.first(), Some(&Seen::Discover));

    // ACT
    run(
        &mut supervisor,
        now + Duration::from_secs(1),
        Input::EffectFailed {
            kind: EffectKind::Discover,
            error: io::Error::other("boom"),
        },
    );
    let backoff = supervisor.next_wake(now + Duration::from_secs(1));
    let links = [link("eth0", 2, LinkState::Up)];
    run(
        &mut supervisor,
        now + Duration::from_secs(1),
        Input::Links(&links),
    );

    // ASSERT
    assert_eq!(
        backoff,
        (now + Duration::from_secs(1)).checked_add(Duration::from_secs(2))
    );
    assert_eq!(
        supervisor.next_wake(now + Duration::from_secs(1)),
        now.checked_add(Duration::from_secs(30))
    );
}

#[test]
fn initialize_records_the_state_change() {
    // ARRANGE
    let mut supervisor = Supervisor::new(Config::default());
    let now = Instant::now();

    // ACT
    let observations = observed(&mut supervisor, now, Input::Command(Command::Initialize));

    // ASSERT
    assert!(observations.contains(&net_observe::Observation {
        level: net_observe::Level::Info,
        event: net_observe::Event::StateChanged {
            from: net_observe::SupervisorState::Uninitialized,
            to: net_observe::SupervisorState::Initializing,
        },
    }));
}

#[test]
fn discovery_records_the_link_inventory_once() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(vec![ethernet("auto", true)]));
    let now = Instant::now();
    let links = [link("eth0", 2, LinkState::Up)];
    run(&mut supervisor, now, Input::Command(Command::Initialize));

    // ACT
    let first = observed(&mut supervisor, now, Input::Links(&links));
    let second = observed(&mut supervisor, now, Input::Carriers(&links));
    let again = observed(&mut supervisor, now, Input::Links(&links));

    // ASSERT
    let discovered: Vec<&net_observe::Observation> = first
        .iter()
        .filter(|observation| {
            matches!(
                observation.event,
                net_observe::Event::LinksDiscovered { .. }
            )
        })
        .collect();
    assert_eq!(discovered.len(), 1);
    assert_eq!(
        discovered[0].event,
        net_observe::Event::LinksDiscovered {
            links: vec![net_observe::LinkSnapshot::from(&links[0])],
        }
    );
    assert!(!second.iter().any(|observation| matches!(
        observation.event,
        net_observe::Event::LinksDiscovered { .. }
    )));
    assert!(!again.iter().any(|observation| matches!(
        observation.event,
        net_observe::Event::LinksDiscovered { .. }
    )));
}

#[test]
fn carrier_probe_records_the_uplink_change() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(vec![ethernet("auto", true)]));
    let now = Instant::now();
    let links = [link("eth0", 2, LinkState::Up)];
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let observations = observed(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    assert!(observations.contains(&net_observe::Observation {
        level: net_observe::Level::Info,
        event: net_observe::Event::UplinkChanged {
            uplink: Some(name("eth0")),
        },
    }));
}

#[test]
fn provisioning_and_snapshot_record_both_transitions_in_order() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(vec![ethernet("auto", true)]));
    let now = Instant::now();
    let links = [link("eth0", 2, LinkState::Up)];
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let mut observations = observed(&mut supervisor, now, Input::Carriers(&links));
    observations.extend(observed(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth0"),
            snapshot: &configured(LinkState::Up),
        },
    ));

    // ASSERT
    assert_eq!(
        transitions(&observations),
        vec![
            (
                net_observe::SupervisorState::Initializing,
                net_observe::SupervisorState::Operational,
            ),
            (
                net_observe::SupervisorState::Operational,
                net_observe::SupervisorState::Ready,
            ),
        ]
    );
}

#[test]
fn carrier_probe_records_the_uplink_before_the_state_transitions() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(vec![ethernet("auto", true)]));
    let now = Instant::now();
    let links = [link("eth0", 2, LinkState::Up)];
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let observations = observed(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    let uplink = observations
        .iter()
        .position(|observation| {
            matches!(observation.event, net_observe::Event::UplinkChanged { .. })
        })
        .expect("the carrier probe should resolve an uplink");
    let changed = observations
        .iter()
        .position(|observation| {
            matches!(observation.event, net_observe::Event::StateChanged { .. })
        })
        .expect("the carrier probe should change the supervisor state");
    assert!(
        uplink < changed,
        "uplink change at {uplink} should precede its state change at {changed}"
    );
}

#[test]
fn transient_owner_without_a_link_is_deferred_until_the_snapshot() {
    // ARRANGE
    let mut supervisor = Supervisor::new(Config::default());
    let now = Instant::now();

    // ACT
    let ready = observed(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0"),
            id: LinkId::new(5),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );
    let snapshot = configured(LinkState::Up);
    let settled = observed(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("br0"),
            snapshot: &snapshot,
        },
    );

    // ASSERT
    assert_eq!(
        count(&ready, |event| matches!(
            event,
            net_observe::Event::OwnerChanged { .. }
        )),
        0
    );
    assert!(settled.contains(&net_observe::Observation {
        level: net_observe::Level::Info,
        event: net_observe::Event::OwnerChanged {
            owner: Some(name("br0")),
            link: Some(LinkState::Up),
        },
    }));
}

#[test]
fn shutdown_from_ready_records_the_reset() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth0"),
            snapshot: &configured(LinkState::Up),
        },
    );
    assert_eq!(supervisor.status().state, State::Ready);

    // ACT
    let observations = observed(&mut supervisor, now, Input::Command(Command::Shutdown));

    // ASSERT
    assert!(observations.contains(&net_observe::Observation {
        level: net_observe::Level::Info,
        event: net_observe::Event::StateChanged {
            from: net_observe::SupervisorState::Ready,
            to: net_observe::SupervisorState::Uninitialized,
        },
    }));
}

#[test]
fn reinitialize_from_ready_records_ready_to_initializing() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &links, &links);
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth0"),
            snapshot: &configured(LinkState::Up),
        },
    );
    assert_eq!(supervisor.status().state, State::Ready);

    // ACT
    let observations = observed(&mut supervisor, now, Input::Command(Command::Initialize));

    // ASSERT
    assert_eq!(
        transitions(&observations),
        vec![(
            net_observe::SupervisorState::Ready,
            net_observe::SupervisorState::Initializing,
        )]
    );
}

#[test]
fn link_event_is_recorded_before_it_is_applied() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(vec![ethernet("auto", true)]));
    let now = Instant::now();
    let links = [link("eth0", 2, LinkState::Up)];
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));
    run(&mut supervisor, now, Input::Carriers(&links));
    let event = netmodel::LinkEvent::Down {
        name: name("eth0"),
        id: LinkId::new(2),
    };

    // ACT
    let observations = observed(&mut supervisor, now, Input::LinkEvent(event.clone()));

    // ASSERT
    assert!(observations.contains(&net_observe::Observation {
        level: net_observe::Level::Info,
        event: net_observe::Event::LinkEvent { event },
    }));
    let recorded = observations
        .iter()
        .position(|observation| matches!(observation.event, net_observe::Event::LinkEvent { .. }))
        .expect("the link event should be recorded");
    let applied = observations
        .iter()
        .position(|observation| {
            matches!(observation.event, net_observe::Event::StateChanged { .. })
        })
        .expect("the link event should change the supervisor state");
    assert!(
        recorded < applied,
        "link event at {recorded} should precede its state change at {applied}"
    );
}

#[test]
fn repeated_link_ready_journals_the_link_once() {
    // ARRANGE
    let mut supervisor = Supervisor::new(Config::default());
    let now = Instant::now();

    // ACT
    let first = observed(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0"),
            id: LinkId::new(5),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );
    let second = observed(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0"),
            id: LinkId::new(5),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );

    // ASSERT
    assert_eq!(
        count(&first, |event| matches!(
            event,
            net_observe::Event::LinkReady { .. }
        )),
        1
    );
    assert_eq!(
        count(&second, |event| matches!(
            event,
            net_observe::Event::LinkReady { .. }
        )),
        0
    );
}

#[test]
fn repeated_enslaved_journals_the_port_once() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(vec![bridge(), ethernet("auto", true)]));
    let now = Instant::now();

    // ACT
    let first = observed(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );
    let second = observed(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );

    // ASSERT
    assert_eq!(
        count(&first, |event| matches!(
            event,
            net_observe::Event::Enslaved { .. }
        )),
        1
    );
    assert_eq!(
        count(&second, |event| matches!(
            event,
            net_observe::Event::Enslaved { .. }
        )),
        0
    );
}

#[test]
fn repeated_detached_for_an_unknown_port_journals_nothing() {
    // ARRANGE
    let mut supervisor = Supervisor::new(Config::default());
    let now = Instant::now();

    // ACT
    let first = observed(&mut supervisor, now, Input::Detached { port: name("eth0") });
    let second = observed(&mut supervisor, now, Input::Detached { port: name("eth0") });

    // ASSERT
    assert!(
        first.is_empty(),
        "a port that was never enslaved must not be recorded as detached"
    );
    assert!(
        second.is_empty(),
        "a repeated detach must not be recorded again"
    );
}

#[test]
fn enslaved_after_detach_journals_the_port_again() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(vec![bridge(), ethernet("auto", true)]));
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );
    run(&mut supervisor, now, Input::Detached { port: name("eth0") });

    // ACT
    let observations = observed(
        &mut supervisor,
        now,
        Input::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    );

    // ASSERT
    assert!(observations.contains(&net_observe::Observation {
        level: net_observe::Level::Info,
        event: net_observe::Event::Enslaved {
            port: name("eth0"),
            master: name("br0"),
        },
    }));
}

#[test]
fn effects_target_the_interface_or_port_they_own() {
    // ARRANGE
    let cases = [
        (Effect::Discover, None),
        (Effect::ProbeCarriers, None),
        (Effect::Publish, None),
        (Effect::SetLinkUp { name: name("eth0") }, Some(name("eth0"))),
        (
            Effect::ConfigureInterface {
                name: name("eth0"),
                v4: None,
                v6: None,
            },
            Some(name("eth0")),
        ),
        (
            Effect::ReconcileInterface { name: name("eth0") },
            Some(name("eth0")),
        ),
        (
            Effect::EnsureLink {
                name: name("br0"),
                spec: LinkSpec::Bridge { stp: false },
            },
            Some(name("br0")),
        ),
        (
            Effect::Enslave {
                port: name("eth0"),
                master: name("br0"),
            },
            Some(name("eth0")),
        ),
        (Effect::Detach { port: name("eth0") }, Some(name("eth0"))),
        (
            Effect::ShutdownInterface { name: name("eth0") },
            Some(name("eth0")),
        ),
        (Effect::WriteResolver { v4: &[], v6: &[] }, None),
    ];

    // ACT / ASSERT
    for (effect, expected) in cases {
        assert_eq!(effect.target(), expected.as_ref());
    }
}

#[test]
fn vlan_link_is_ensured_after_its_bridge() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("auto", true),
        bridge(),
        vlan("br0.100", "br0", 100),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let mut seen = run(&mut supervisor, now, Input::Carriers(&links));
    seen.extend(run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0"),
            id: LinkId::new(5),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    ));
    seen.extend(run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0.100"),
            id: LinkId::new(6),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    ));
    seen.extend(run(
        &mut supervisor,
        now,
        Input::Command(Command::Reconcile),
    ));

    // ASSERT
    let bridge = seen.iter().position(|effect| {
        matches!(
            effect,
            Seen::Link {
                name: target,
                spec: LinkSpec::Bridge { .. }
            } if *target == name("br0")
        )
    });
    let vlan = seen.iter().position(|effect| {
        matches!(
            effect,
            Seen::Link {
                name: target,
                spec: LinkSpec::Vlan { parent, id }
            } if *target == name("br0.100")
                && *parent == name("br0")
                && *id == VlanId::try_from(100).expect("valid vlan id")
        )
    });
    assert!(bridge.is_some(), "the bridge link must be ensured");
    assert!(vlan.is_some(), "the vlan link must be ensured");
    assert!(
        bridge < vlan,
        "the bridge must be ensured before the vlan stacked on it"
    );
    assert!(
        !seen
            .iter()
            .any(|effect| matches!(effect, Seen::Enslave { port, .. } if *port == name("br0.100")))
    );
    assert!(seen.iter().any(|effect| matches!(
        effect,
        Seen::Configure {
            name: target,
            v4: true,
            ..
        } if *target == name("br0.100")
    )));
}

#[test]
fn vlan_on_a_missing_parent_is_not_ensured() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("auto", true),
        vlan("br9.100", "br9", 100),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    assert!(!seen.iter().any(|effect| matches!(
        effect,
        Seen::Link { name: target, .. } if *target == name("br9.100")
    )));
}

#[test]
fn reconcile_ensures_the_vlan_again_when_it_is_gone() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(
        vec![
            ethernet("auto", true),
            bridge(),
            vlan("br0.100", "br0", 100),
        ],
        &links,
        &links,
    );
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0"),
            id: LinkId::new(5),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );
    run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0.100"),
            id: LinkId::new(6),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );
    run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Deleted {
            name: name("br0.100"),
            id: LinkId::new(6),
        }),
    );

    // ACT
    let seen = run(&mut supervisor, now, Input::Command(Command::Reconcile));

    // ASSERT
    assert!(seen.iter().any(|effect| matches!(
        effect,
        Seen::Link {
            name: target,
            spec: LinkSpec::Vlan { .. }
        } if *target == name("br0.100")
    )));
}

#[test]
fn vlan_chain_follows_declaration_order() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("auto", true),
        vlan("vlan100", "auto", 100),
        vlan("vlan200", "vlan100", 200),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    let first = seen.iter().position(|effect| {
        matches!(
            effect,
            Seen::Link {
                name: target,
                spec: LinkSpec::Vlan { parent, .. }
            } if *target == name("vlan100") && *parent == name("eth0")
        )
    });
    let second = seen.iter().position(|effect| {
        matches!(
            effect,
            Seen::Link {
                name: target,
                spec: LinkSpec::Vlan { parent, .. }
            } if *target == name("vlan200") && *parent == name("vlan100")
        )
    });
    assert!(first.is_some(), "the first vlan must be ensured");
    assert!(second.is_some(), "the stacked vlan must be ensured");
    assert!(first < second, "the chain must follow declaration order");
}

#[test]
fn vlan_chain_declared_in_reverse_order_is_queued_in_parent_order() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("auto", true),
        vlan("vlan200", "vlan100", 200),
        vlan("vlan100", "auto", 100),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    let parent = seen.iter().position(|effect| {
        matches!(
            effect,
            Seen::Link {
                name: target,
                spec: LinkSpec::Vlan { parent, .. }
            } if *target == name("vlan100") && *parent == name("eth0")
        )
    });
    let stacked = seen.iter().position(|effect| {
        matches!(
            effect,
            Seen::Link {
                name: target,
                spec: LinkSpec::Vlan { parent, .. }
            } if *target == name("vlan200") && *parent == name("vlan100")
        )
    });
    assert!(parent.is_some(), "the parent vlan must be ensured");
    assert!(
        stacked.is_some(),
        "the stacked vlan must be ensured regardless of declaration order"
    );
    assert!(
        parent < stacked,
        "the parent vlan must be ensured before the stacked one"
    );
}

#[test]
fn vlan_addresses_are_configured_as_soon_as_the_link_is_ready() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(
        vec![
            ethernet("auto", true),
            bridge(),
            vlan("br0.100", "br0", 100),
        ],
        &links,
        &links,
    );
    let now = Instant::now();

    // ACT
    let seen = run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0.100"),
            id: LinkId::new(6),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );

    // ASSERT
    assert!(
        seen.iter().any(|effect| matches!(
            effect,
            Seen::Configure {
                name: target,
                v4: true,
                ..
            } if *target == name("br0.100")
        )),
        "the vlan address must be configured without waiting for reconciliation"
    );
}

#[test]
fn bridge_over_vlan_is_created_at_boot() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("auto", true),
        vlan("vlan100", "auto", 100),
        bridge_on("vlan100"),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    let vlan = seen.iter().position(|effect| {
        matches!(
            effect,
            Seen::Link {
                name: target,
                spec: LinkSpec::Vlan { .. }
            } if *target == name("vlan100")
        )
    });
    let bridge = seen.iter().position(|effect| {
        matches!(
            effect,
            Seen::Link {
                name: target,
                spec: LinkSpec::Bridge { .. }
            } if *target == name("br0")
        )
    });
    assert!(vlan.is_some(), "the vlan link must be ensured");
    assert!(bridge.is_some(), "the bridge over the vlan must be ensured");
    assert!(
        vlan < bridge,
        "the vlan must be ensured before the bridge stacked on it"
    );
    assert!(seen.iter().any(|effect| matches!(
        effect,
        Seen::Enslave { port, master }
            if *port == name("vlan100") && *master == name("br0")
    )));
}

#[test]
fn bridge_stays_the_layer_three_owner_when_a_vlan_becomes_ready() {
    // ARRANGE
    let mut supervisor = Supervisor::new(config(vec![bridge(), vlan("br0.100", "br0", 100)]));
    let now = Instant::now();

    // ACT
    run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0"),
            id: LinkId::new(5),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );
    let after_bridge = supervisor.status().owner;
    run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("br0.100"),
            id: LinkId::new(6),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );

    // ASSERT
    assert_eq!(after_bridge, Some(name("br0")));
    assert_eq!(
        supervisor.status().owner,
        Some(name("br0")),
        "the ready vlan must not steal layer 3 from the bridge"
    );
}

#[test]
fn bond_is_created_and_enslaves_its_ports() {
    // ARRANGE
    let links = [
        link("eno1", 2, LinkState::Up),
        link("eno2", 3, LinkState::Up),
    ];
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("eno1", true),
        ethernet("eno2", true),
        bond(
            "bond0",
            &["eno1", "eno2"],
            netmodel::bond::Mode::ActiveBackup,
        ),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    let ensured = seen
        .iter()
        .filter(
            |effect| matches!(effect, Seen::Link { name: target, .. } if *target == name("bond0")),
        )
        .count();
    assert_eq!(ensured, 1, "the bond must be ensured exactly once");
    assert!(seen.contains(&Seen::Link {
        name: name("bond0"),
        spec: bond_spec(netmodel::bond::Mode::ActiveBackup),
    }));
    for port in ["eno1", "eno2"] {
        assert!(seen.contains(&Seen::Enslave {
            port: name(port),
            master: name("bond0"),
        }));
    }
    assert!(!seen.iter().any(|effect| matches!(
        effect,
        Seen::Enslave { master, .. } if *master != name("bond0")
    )));
}

#[test]
fn bond_is_the_uplink_when_configured() {
    // ARRANGE
    let links = [
        link("eno1", 2, LinkState::Up),
        link("eno2", 3, LinkState::Up),
    ];
    let supervisor = boot(
        vec![
            ethernet("eno1", true),
            ethernet("eno2", true),
            bond(
                "bond0",
                &["eno1", "eno2"],
                netmodel::bond::Mode::ActiveBackup,
            ),
        ],
        &links,
        &links,
    );

    // ACT
    let status = supervisor.status();

    // ASSERT
    assert_eq!(status.uplink, Some(name("bond0")));
    assert_eq!(status.state, State::Operational);
}

#[test]
fn bridge_over_bond_is_created_at_boot() {
    // ARRANGE
    let links = [
        link("eno1", 2, LinkState::Up),
        link("eno2", 3, LinkState::Up),
    ];
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("eno1", true),
        ethernet("eno2", true),
        bond(
            "bond0",
            &["eno1", "eno2"],
            netmodel::bond::Mode::ActiveBackup,
        ),
        bridge(),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    let bond_link = seen.iter().position(|effect| {
        matches!(
            effect,
            Seen::Link { name: target, spec: LinkSpec::Bond { .. } } if *target == name("bond0")
        )
    });
    let bridge_link = seen.iter().position(|effect| {
        matches!(
            effect,
            Seen::Link { name: target, spec: LinkSpec::Bridge { .. } } if *target == name("br0")
        )
    });
    assert!(bond_link.is_some(), "the bond must be ensured");
    assert!(
        bridge_link.is_some(),
        "the bridge over the bond must be ensured"
    );
    assert!(
        bond_link < bridge_link,
        "the bond must be ensured before the bridge stacked on it"
    );
    assert!(seen.contains(&Seen::Enslave {
        port: name("bond0"),
        master: name("br0"),
    }));
}

#[test]
fn bond_active_port_change_is_journaled() {
    // ARRANGE
    let inventory = bond_active_inventory(Some(LinkId::new(2)));
    let mut supervisor = boot(
        vec![
            ethernet("eno1", true),
            ethernet("eno2", true),
            bond(
                "bond0",
                &["eno1", "eno2"],
                netmodel::bond::Mode::ActiveBackup,
            ),
        ],
        &inventory,
        &inventory,
    );
    let now = Instant::now();

    // ACT
    let initial = observed(&mut supervisor, now, Input::Links(&inventory));
    let moved = observed(
        &mut supervisor,
        now,
        Input::Links(&bond_active_inventory(Some(LinkId::new(3)))),
    );

    // ASSERT
    assert_eq!(
        bond_changes(&initial),
        vec![(name("bond0"), Some(name("eno1")))]
    );
    assert_eq!(
        bond_changes(&moved),
        vec![(name("bond0"), Some(name("eno2")))]
    );
}

#[test]
fn unchanged_bond_active_port_is_not_journaled() {
    // ARRANGE
    let inventory = bond_active_inventory(Some(LinkId::new(2)));
    let mut supervisor = boot(
        vec![
            ethernet("eno1", true),
            ethernet("eno2", true),
            bond(
                "bond0",
                &["eno1", "eno2"],
                netmodel::bond::Mode::ActiveBackup,
            ),
        ],
        &inventory,
        &inventory,
    );
    let now = Instant::now();
    let mut journal = net_observe::journal::Journal::new();

    // ACT
    let _unused = supervisor.step(now, Input::Links(&inventory), &mut journal);
    let _unused = supervisor.step(now, Input::Links(&inventory), &mut journal);
    let observations: Vec<net_observe::Observation> = journal.drain().collect();

    // ASSERT
    assert_eq!(
        count(&observations, |event| matches!(
            event,
            net_observe::Event::BondActivePortChanged { .. }
        )),
        1
    );
}

#[test]
fn lacp_bond_does_not_report_an_active_port() {
    // ARRANGE
    let inventory = bond_active_inventory(Some(LinkId::new(2)));
    let mut supervisor = boot(
        vec![
            ethernet("eno1", true),
            ethernet("eno2", true),
            bond("bond0", &["eno1", "eno2"], netmodel::bond::Mode::Lacp),
        ],
        &inventory,
        &inventory,
    );
    let now = Instant::now();

    // ACT
    let observations = observed(&mut supervisor, now, Input::Links(&inventory));

    // ASSERT
    assert_eq!(bond_changes(&observations), Vec::new());
}

#[test]
fn bond_primary_is_kept_in_the_link_spec() {
    // ARRANGE
    let links = [
        link("eno1", 2, LinkState::Up),
        link("eno2", 3, LinkState::Up),
    ];
    let mut interface = bond(
        "bond0",
        &["eno1", "eno2"],
        netmodel::bond::Mode::ActiveBackup,
    );
    interface.bond.as_mut().expect("bond block").primary = Some(name("eno2"));
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("eno1", true),
        ethernet("eno2", true),
        interface,
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    assert!(seen.contains(&Seen::Link {
        name: name("bond0"),
        spec: LinkSpec::Bond {
            options: netmodel::bond::Options {
                primary: Some(name("eno2")),
                ..netmodel::bond::Options::default()
            },
        },
    }));
}

#[test]
fn bond_primary_is_kept_when_its_port_is_not_discovered() {
    // ARRANGE
    let links = [link("eno1", 2, LinkState::Up)];
    let mut interface = bond(
        "bond0",
        &["eno1", "eno2"],
        netmodel::bond::Mode::ActiveBackup,
    );
    interface.bond.as_mut().expect("bond block").primary = Some(name("eno2"));
    let mut supervisor = Supervisor::new(config(vec![ethernet("eno1", true), interface]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    assert!(seen.contains(&Seen::Link {
        name: name("bond0"),
        spec: LinkSpec::Bond {
            options: netmodel::bond::Options {
                primary: Some(name("eno2")),
                ..netmodel::bond::Options::default()
            },
        },
    }));
    assert!(seen.contains(&Seen::Enslave {
        port: name("eno1"),
        master: name("bond0"),
    }));
    assert!(
        !seen
            .iter()
            .any(|effect| matches!(effect, Seen::Enslave { port, .. } if *port == name("eno2")))
    );
}

#[test]
fn bond_without_an_active_port_is_journaled_once() {
    // ARRANGE
    let inventory = bond_active_inventory(None);
    let mut supervisor = boot(
        vec![
            ethernet("eno1", true),
            ethernet("eno2", true),
            bond(
                "bond0",
                &["eno1", "eno2"],
                netmodel::bond::Mode::ActiveBackup,
            ),
        ],
        &inventory,
        &inventory,
    );
    let now = Instant::now();
    let mut journal = net_observe::journal::Journal::new();

    // ACT
    let _unused = supervisor.step(now, Input::Links(&inventory), &mut journal);
    let _unused = supervisor.step(now, Input::Links(&inventory), &mut journal);
    let observations: Vec<net_observe::Observation> = journal.drain().collect();

    // ASSERT
    assert_eq!(bond_changes(&observations), vec![(name("bond0"), None)]);
}

#[test]
fn recreated_bond_reports_its_active_port_again() {
    // ARRANGE
    let inventory = bond_active_inventory(Some(LinkId::new(2)));
    let mut supervisor = boot(
        vec![
            ethernet("eno1", true),
            ethernet("eno2", true),
            bond(
                "bond0",
                &["eno1", "eno2"],
                netmodel::bond::Mode::ActiveBackup,
            ),
        ],
        &inventory,
        &inventory,
    );
    let now = Instant::now();
    let initial = observed(&mut supervisor, now, Input::Links(&inventory));
    run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Deleted {
            name: name("bond0"),
            id: LinkId::new(4),
        }),
    );
    run(&mut supervisor, now, Input::Links(&inventory));
    run(&mut supervisor, now, Input::Carriers(&inventory));

    // ACT
    let recreated = observed(&mut supervisor, now, Input::Links(&inventory));

    // ASSERT
    assert_eq!(
        bond_changes(&initial),
        vec![(name("bond0"), Some(name("eno1")))]
    );
    assert_eq!(
        bond_changes(&recreated),
        vec![(name("bond0"), Some(name("eno1")))]
    );
}

#[test]
fn reconcile_ensures_the_bond_again_when_it_is_gone() {
    // ARRANGE
    let links = [
        link("eno1", 2, LinkState::Up),
        link("eno2", 3, LinkState::Up),
    ];
    let mut supervisor = boot(
        vec![
            ethernet("eno1", true),
            ethernet("eno2", true),
            bond(
                "bond0",
                &["eno1", "eno2"],
                netmodel::bond::Mode::ActiveBackup,
            ),
        ],
        &links,
        &links,
    );
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("bond0"),
            id: LinkId::new(4),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );
    for port in ["eno1", "eno2"] {
        run(
            &mut supervisor,
            now,
            Input::Enslaved {
                port: name(port),
                master: name("bond0"),
            },
        );
    }
    run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Deleted {
            name: name("bond0"),
            id: LinkId::new(4),
        }),
    );
    run(&mut supervisor, now, Input::Links(&links));
    run(&mut supervisor, now, Input::Carriers(&links));

    // ACT
    let seen = run(&mut supervisor, now, Input::Command(Command::Reconcile));

    // ASSERT
    assert!(
        seen.contains(&Seen::Link {
            name: name("bond0"),
            spec: bond_spec(netmodel::bond::Mode::ActiveBackup),
        }),
        "a bond absent from the inventory must be ensured again"
    );
}

#[test]
fn bond_with_a_missing_port_enslaves_only_the_present_one() {
    // ARRANGE
    let links = [link("eno1", 2, LinkState::Up)];
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("eno1", true),
        bond(
            "bond0",
            &["eno1", "eno9"],
            netmodel::bond::Mode::ActiveBackup,
        ),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    assert!(seen.contains(&Seen::Link {
        name: name("bond0"),
        spec: bond_spec(netmodel::bond::Mode::ActiveBackup),
    }));
    assert!(seen.contains(&Seen::Enslave {
        port: name("eno1"),
        master: name("bond0"),
    }));
    assert!(
        !seen.iter().any(|effect| {
            matches!(effect, Seen::Enslave { port, .. } if *port == name("eno9"))
        })
    );
}

#[test]
fn bond_with_no_port_carrier_is_degraded() {
    // ARRANGE
    let links = [
        link("eno1", 2, LinkState::NoCarrier),
        link("eno2", 3, LinkState::NoCarrier),
        link("eno9", 9, LinkState::Up),
    ];
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("eno1", true),
        ethernet("eno2", true),
        bond(
            "bond0",
            &["eno1", "eno2"],
            netmodel::bond::Mode::ActiveBackup,
        ),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
    assert!(
        !seen.iter().any(
            |effect| matches!(effect, Seen::Link { name: target, .. } if *target == name("bond0"))
        ),
        "a bond without a live port must not be ensured"
    );
    assert!(
        !seen.iter().any(|effect| matches!(
            effect,
            Seen::Configure { name: target, .. } if *target == name("bond0")
        )),
        "a bond without a live port must not own layer 3"
    );
}

#[test]
fn bond_with_one_port_up_resolves_the_uplink() {
    // ARRANGE
    let links = [
        link("eno1", 2, LinkState::Up),
        link("eno2", 3, LinkState::NoCarrier),
    ];
    let supervisor = boot(
        vec![
            ethernet("eno1", true),
            ethernet("eno2", true),
            bond(
                "bond0",
                &["eno1", "eno2"],
                netmodel::bond::Mode::ActiveBackup,
            ),
        ],
        &links,
        &links,
    );

    // ACT
    let status = supervisor.status();

    // ASSERT
    assert_eq!(status.uplink, Some(name("bond0")));
    assert_eq!(
        status.state,
        State::Operational,
        "a single live port keeps the bond selected as the uplink"
    );
}

#[test]
fn bond_ports_are_not_configured() {
    // ARRANGE
    let links = [
        link("eno1", 2, LinkState::Up),
        link("eno2", 3, LinkState::Up),
    ];
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("eno1", true),
        ethernet("eno2", true),
        bond(
            "bond0",
            &["eno1", "eno2"],
            netmodel::bond::Mode::ActiveBackup,
        ),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let mut seen = run(&mut supervisor, now, Input::Carriers(&links));
    seen.extend(run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("bond0"),
            id: LinkId::new(4),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    ));

    // ASSERT
    assert!(
        seen.iter().any(|effect| matches!(
            effect,
            Seen::Configure {
                name: target,
                v4: true,
                ..
            } if *target == name("bond0")
        )),
        "the bond must own layer 3"
    );
    for port in ["eno1", "eno2"] {
        assert!(
            !seen.iter().any(|effect| matches!(
                effect,
                Seen::Configure { name: target, .. } if *target == name(port)
            )),
            "a bond port must not receive layer 3"
        );
    }
}

#[test]
fn deleted_bond_re_enslaves_its_ports_on_recovery() {
    // ARRANGE
    let links = [
        link("eno1", 2, LinkState::Up),
        link("eno2", 3, LinkState::Up),
    ];
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("eno1", true),
        ethernet("eno2", true),
        bond(
            "bond0",
            &["eno1", "eno2"],
            netmodel::bond::Mode::ActiveBackup,
        ),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));
    run(&mut supervisor, now, Input::Carriers(&links));
    run(
        &mut supervisor,
        now,
        Input::LinkReady {
            name: name("bond0"),
            id: LinkId::new(4),
            mac: Mac::default(),
            mtu: 1500,
            state: LinkState::Up,
        },
    );
    for port in ["eno1", "eno2"] {
        run(
            &mut supervisor,
            now,
            Input::Enslaved {
                port: name(port),
                master: name("bond0"),
            },
        );
    }
    run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Deleted {
            name: name("bond0"),
            id: LinkId::new(4),
        }),
    );

    // ACT
    let mut seen = run(&mut supervisor, now, Input::Links(&links));
    seen.extend(run(&mut supervisor, now, Input::Carriers(&links)));

    // ASSERT
    for port in ["eno1", "eno2"] {
        assert!(
            seen.contains(&Seen::Enslave {
                port: name(port),
                master: name("bond0"),
            }),
            "the recreated bond must enslave its port again"
        );
    }
}

#[test]
fn vlan_on_the_bond_resolves_auto() {
    // ARRANGE
    let links = [
        link("eno1", 2, LinkState::Up),
        link("eno2", 3, LinkState::Up),
    ];
    let mut supervisor = Supervisor::new(config(vec![
        ethernet("eno1", true),
        ethernet("eno2", true),
        bond(
            "bond0",
            &["eno1", "eno2"],
            netmodel::bond::Mode::ActiveBackup,
        ),
        vlan("vlan100", "auto", 100),
    ]));
    let now = Instant::now();
    run(&mut supervisor, now, Input::Command(Command::Initialize));
    run(&mut supervisor, now, Input::Links(&links));

    // ACT
    let seen = run(&mut supervisor, now, Input::Carriers(&links));

    // ASSERT
    let bond_link = seen.iter().position(|effect| {
        matches!(
            effect,
            Seen::Link {
                name: target,
                spec: LinkSpec::Bond { .. }
            } if *target == name("bond0")
        )
    });
    let vlan_link = seen.iter().position(|effect| {
        matches!(
            effect,
            Seen::Link {
                name: target,
                spec: LinkSpec::Vlan { parent, id }
            } if *target == name("vlan100")
                && *parent == name("bond0")
                && *id == VlanId::try_from(100).expect("valid vlan id")
        )
    });
    assert!(bond_link.is_some(), "the bond must be ensured");
    assert!(
        vlan_link.is_some(),
        "the vlan parent alias must resolve to the bond"
    );
    assert!(
        bond_link < vlan_link,
        "the bond must be ensured before the vlan stacked on it"
    );
}

#[test]
fn declared_ethernet_is_the_uplink() {
    // ARRANGE
    let links = [
        link("eth0", 2, LinkState::Up),
        link("eth1", 3, LinkState::Up),
    ];

    // ACT
    let supervisor = boot(vec![ethernet("eth1", true)], &links, &links);

    // ASSERT
    assert_eq!(supervisor.status().uplink, Some(name("eth1")));
    assert_eq!(supervisor.status().state, State::Operational);
}

#[test]
fn auto_ethernet_resolves_to_the_single_carrier_link() {
    // ARRANGE
    let links = [
        link("eth0", 2, LinkState::Up),
        link("eth1", 3, LinkState::NoCarrier),
    ];

    // ACT
    let supervisor = boot(vec![ethernet("auto", true)], &links, &links);

    // ASSERT
    assert_eq!(supervisor.status().uplink, Some(name("eth0")));
    assert_eq!(supervisor.status().state, State::Operational);
}

#[test]
fn two_unbonded_carrier_links_degrade() {
    // ARRANGE
    let links = [
        link("eth0", 2, LinkState::Up),
        link("eth1", 3, LinkState::Up),
    ];

    // ACT
    let supervisor = boot(vec![ethernet("auto", true)], &links, &links);

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
    assert_eq!(supervisor.status().uplink, None);
}

#[test]
fn deleted_uplink_degrades() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &links, &links);
    let now = Instant::now();

    // ACT
    run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Deleted {
            name: name("eth0"),
            id: LinkId::new(2),
        }),
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
    assert_eq!(supervisor.status().uplink, None);
}

#[test]
fn deleted_uplink_does_not_adopt_another_link() {
    // ARRANGE
    let links = [
        link("eth0", 2, LinkState::Up),
        link("eth1", 3, LinkState::Up),
    ];
    let mut supervisor = boot(vec![ethernet("eth0", true)], &links, &links);
    let now = Instant::now();
    assert_eq!(supervisor.status().uplink, Some(name("eth0")));

    // ACT
    run(
        &mut supervisor,
        now,
        Input::LinkEvent(netmodel::LinkEvent::Deleted {
            name: name("eth0"),
            id: LinkId::new(2),
        }),
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
    assert_eq!(supervisor.status().uplink, None);
}

#[test]
fn uplink_change_while_ready_degrades() {
    // ARRANGE
    let initial = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &initial, &initial);
    let now = Instant::now();
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth0"),
            snapshot: &configured(LinkState::Up),
        },
    );
    assert_eq!(supervisor.status().state, State::Ready);
    let inventory = [
        link("eth0", 2, LinkState::Up),
        link("eth1", 3, LinkState::Up),
    ];

    // ACT
    run(&mut supervisor, now, Input::Links(&inventory));

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);
    assert_eq!(supervisor.status().uplink, None);
}

#[test]
fn owner_snapshot_failure_degrades_and_recovery_restores_ready() {
    // ARRANGE
    let links = [link("eth0", 2, LinkState::Up)];
    let mut supervisor = boot(vec![ethernet("auto", true)], &links, &links);
    let now = Instant::now();

    // ACT
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth0"),
            snapshot: &failed(),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Degraded);

    // ACT
    run(
        &mut supervisor,
        now,
        Input::InterfaceSnapshot {
            name: name("eth0"),
            snapshot: &configured(LinkState::Up),
        },
    );

    // ASSERT
    assert_eq!(supervisor.status().state, State::Ready);
}
