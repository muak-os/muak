//! Deterministic in-memory runtime for driving time, entropy, links, sockets, and events in tests.

mod address;
mod clock;
mod event;
mod handle;
mod link;
mod route;
mod socket;
mod udp;

use alloc::collections::VecDeque;
use std::io::{Error, ErrorKind};
use std::sync::Mutex;
use std::time::{Instant, SystemTime};

use crate::error::{Result, RuntimeError};
use crate::{Runtime, SocketId};

/// Deterministic in-memory runtime.
pub struct Mock {
    state: Mutex<State>,
}

struct State {
    now: Instant,
    wall: SystemTime,
    entropy: u64,
    next_link_id: u32,
    next_socket: u32,
    links: Vec<netmodel::Link>,
    bridges: Vec<(netmodel::Name, bool)>,
    vlans: Vec<(netmodel::Name, netmodel::Name, netmodel::VlanId)>,
    bonds: Vec<(netmodel::Name, netmodel::bond::Options)>,
    addresses: Vec<(netmodel::Name, netmodel::Address)>,
    default_routes: Vec<(netmodel::Name, core::net::IpAddr)>,
    events: VecDeque<netmodel::LinkEvent>,
    sockets: Vec<Socket>,
    udp: Vec<udp::Datagram>,
}

struct Socket {
    id: u32,
    sent: Vec<Frame>,
    received: VecDeque<Frame>,
}

struct Frame {
    bytes: Vec<u8>,
    peer: Option<core::net::Ipv6Addr>,
}

impl State {
    fn socket(&self, id: SocketId) -> Result<&Socket> {
        self.sockets
            .iter()
            .find(|socket| socket.id == id.get())
            .ok_or_else(not_found)
    }

    fn socket_mut(&mut self, id: SocketId) -> Result<&mut Socket> {
        self.sockets
            .iter_mut()
            .find(|socket| socket.id == id.get())
            .ok_or_else(not_found)
    }

    fn udp(&self, id: SocketId) -> Result<&udp::Datagram> {
        self.udp
            .iter()
            .find(|datagram| datagram.id == id.get())
            .ok_or_else(not_found)
    }

    fn udp_mut(&mut self, id: SocketId) -> Result<&mut udp::Datagram> {
        self.udp
            .iter_mut()
            .find(|datagram| datagram.id == id.get())
            .ok_or_else(not_found)
    }
}

impl Runtime for Mock {
    type Address = Self;
    type Clock = Self;
    type Entropy = Self;
    type Events = Self;
    type Icmpv6 = Self;
    type Link = Self;
    type Packet = Self;
    type Route = Self;
    type Udp = Self;

    fn address(&self) -> &Self::Address {
        self
    }

    fn clock(&self) -> &Self::Clock {
        self
    }

    fn entropy(&self) -> &Self::Entropy {
        self
    }

    fn events(&self) -> &Self::Events {
        self
    }

    fn icmpv6(&self) -> &Self::Icmpv6 {
        self
    }

    fn link(&self) -> &Self::Link {
        self
    }

    fn packet(&self) -> &Self::Packet {
        self
    }

    fn route(&self) -> &Self::Route {
        self
    }

    fn udp(&self) -> &Self::Udp {
        self
    }
}

fn sent_frames(state: &State, id: SocketId) -> Result<Vec<Vec<u8>>> {
    let socket = state.socket(id)?;

    Ok(socket
        .sent
        .iter()
        .map(|frame| frame.bytes.clone())
        .collect())
}

fn sent_frames_with_peer(
    state: &State,
    id: SocketId,
) -> Result<Vec<(Vec<u8>, Option<core::net::Ipv6Addr>)>> {
    let socket = state.socket(id)?;

    Ok(socket
        .sent
        .iter()
        .map(|frame| (frame.bytes.clone(), frame.peer))
        .collect())
}

fn require_link(state: &State, name: &netmodel::Name) -> Result<()> {
    if state.links.iter().any(|link| &link.name == name) {
        return Ok(());
    }

    Err(not_found())
}

fn queue_inbound(state: &mut State, id: SocketId, frame: Frame) -> Result<()> {
    state
        .socket_mut(id)
        .map(|socket| socket.received.push_back(frame))
}

fn retain_socket<T>(table: &mut Vec<T>, id: SocketId, id_of: impl Fn(&T) -> u32) -> Result<()> {
    let before = table.len();
    table.retain(|entry| id_of(entry) != id.get());
    if table.len() == before {
        return Err(not_found());
    }

    Ok(())
}

fn copy_into(bytes: &[u8], buf: &mut [u8]) -> usize {
    let len = bytes.len().min(buf.len());
    if let (Some(source), Some(target)) = (bytes.get(..len), buf.get_mut(..len)) {
        target.copy_from_slice(source);
    }

    len
}

fn not_found() -> RuntimeError {
    RuntimeError::Io(Error::from(ErrorKind::NotFound))
}

fn would_block() -> RuntimeError {
    RuntimeError::Io(Error::from(ErrorKind::WouldBlock))
}

fn invalid_input() -> RuntimeError {
    RuntimeError::Io(Error::from(ErrorKind::InvalidInput))
}

#[cfg(test)]
mod tests {
    //! Behaviour tests for the deterministic mock runtime.

    use core::future::Future;
    use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
    use core::pin::pin;
    use core::task::{Context, Poll, Waker};
    use core::time::Duration;
    use std::time::{Instant, SystemTime};

    use super::Mock;
    use crate::error::RuntimeError;
    use crate::{
        Address, Clock as _, Entropy as _, Events, Icmpv6, Link, Packet, Route, Runtime, SocketId,
        Udp,
    };

    fn runtime() -> Mock {
        Mock::new(Instant::now(), SystemTime::UNIX_EPOCH)
    }

    fn link(name: &netmodel::Name, id: u32) -> netmodel::Link {
        let state = netmodel::LinkState::Down;

        netmodel::Link {
            name: *name,
            id: netmodel::LinkId::new(id),
            mac: mac::Mac::default(),
            mtu: 1500,
            admin: state.admin(),
            carrier: state.carrier(),
            kind: netmodel::LinkKind::Other,
            master: None,
            bond: None,
        }
    }

    fn spec(kind: ip_method::SocketKind) -> ip_method::SocketSpec {
        ip_method::SocketSpec {
            slot: ip_method::SocketSlot::Primary,
            kind,
            link: netmodel::Name::new("eth0").expect("valid name"),
            bind: None,
            peer: None,
        }
    }

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);

        match Future::poll(future.as_mut(), &mut context) {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("mock future must be ready"),
        }
    }

    fn bundle_clock<R: Runtime>(runtime: &R) -> Instant {
        runtime.clock().now()
    }

    fn assert_bundle<R: Runtime>() {}

    fn kind(error: RuntimeError) -> std::io::ErrorKind {
        match error {
            RuntimeError::Io(source) => source.kind(),
        }
    }

    #[test]
    fn clock_is_settable() {
        // ARRANGE
        let start = Instant::now();
        let mock = Mock::new(start, SystemTime::UNIX_EPOCH);
        let later = start
            .checked_add(Duration::from_secs(5))
            .expect("no overflow");
        let wall = SystemTime::UNIX_EPOCH
            .checked_add(Duration::from_secs(60))
            .expect("no overflow");

        // ACT
        mock.set_now(later);
        mock.set_wall(wall);

        // ASSERT
        assert_eq!(mock.now(), later);
        assert_eq!(mock.wall_now(), wall);
    }

    #[test]
    fn entropy_is_a_deterministic_counter() {
        // ARRANGE
        let first = runtime();
        let second = runtime();
        let mut left = [0_u8; 4];
        let mut right = [0_u8; 4];
        let mut next = [0_u8; 2];

        // ACT
        first.fill(&mut left);
        second.fill(&mut right);
        first.fill(&mut next);

        // ASSERT
        assert_eq!(left, [0, 1, 2, 3]);
        assert_eq!(right, left);
        assert_eq!(next, [4, 5]);
    }

    #[test]
    fn packet_socket_round_trips_frames() {
        // ARRANGE
        let mock = runtime();
        let spec = spec(ip_method::SocketKind::RawL2);
        let mut buf = [0_u8; 8];

        // ACT
        let id = block_on(Packet::open(&mock, &spec)).expect("open socket");
        let sent = block_on(Packet::send(&mock, id, b"hello")).expect("send frame");
        mock.push_inbound(id, b"world").expect("queue frame");
        let received = block_on(Packet::recv(&mock, id, &mut buf)).expect("receive frame");
        let frames = mock.sent(id).expect("sent frames");
        let closed = block_on(Packet::close(&mock, id)).is_ok();
        let after_close = block_on(Packet::recv(&mock, id, &mut buf));

        // ASSERT
        assert_eq!(sent, 5);
        assert_eq!(received, 5);
        assert_eq!(&buf[..received], b"world");
        assert_eq!(frames, vec![b"hello".to_vec()]);
        assert!(closed);
        assert_eq!(
            kind(after_close.expect_err("closed socket")),
            std::io::ErrorKind::NotFound
        );
    }

    #[test]
    fn icmpv6_socket_reports_source() {
        // ARRANGE
        let mock = runtime();
        let spec = spec(ip_method::SocketKind::RawIcmpv6);
        let source = Ipv6Addr::LOCALHOST;
        let mut buf = [0_u8; 4];

        // ACT
        let id = block_on(Icmpv6::open(&mock, &spec)).expect("open socket");
        let sent = block_on(Icmpv6::send(&mock, id, source, b"ping")).expect("send payload");
        mock.push_inbound_from(id, b"pong", source)
            .expect("queue frame");
        let (received, from) =
            block_on(Icmpv6::recv(&mock, id, &mut buf)).expect("receive payload");
        let with_peer = mock.sent_with_peer(id).expect("sent frames");

        // ASSERT
        assert_eq!(sent, 4);
        assert_eq!(received, 4);
        assert_eq!(from, Some(source));
        assert_eq!(&buf[..received], b"pong");
        assert_eq!(with_peer, vec![(b"ping".to_vec(), Some(source))]);
    }

    #[test]
    fn udp_socket_round_trips_payloads_and_preserves_endpoints() {
        // ARRANGE
        let mock = runtime();
        let mut spec = spec(ip_method::SocketKind::Udp);
        let bind = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 68));
        let peer = SocketAddr::from((Ipv4Addr::BROADCAST, 67));
        spec.bind = Some(bind);
        spec.peer = Some(peer);
        let mut buf = [0_u8; 8];

        // ACT
        let id = block_on(Udp::open(&mock, &spec)).expect("open socket");
        let sent = block_on(Udp::send(&mock, id, b"offer")).expect("send payload");
        mock.push_inbound_udp(id, b"ack").expect("queue payload");
        let received = block_on(Udp::recv(&mock, id, &mut buf)).expect("receive payload");
        let endpoints = mock.udp_endpoints(id).expect("endpoints");
        let payloads = mock.udp_sent(id).expect("sent payloads");
        let empty = block_on(Udp::recv(&mock, id, &mut buf));
        block_on(Udp::close(&mock, id)).expect("close socket");
        let after_close = block_on(Udp::recv(&mock, id, &mut buf));

        // ASSERT
        assert_eq!(sent, 5);
        assert_eq!(received, 3);
        assert_eq!(&buf[..received], b"ack");
        assert_eq!(endpoints, (Some(bind), Some(peer)));
        assert_eq!(payloads, vec![b"offer".to_vec()]);
        assert_eq!(
            kind(empty.expect_err("empty socket")),
            std::io::ErrorKind::WouldBlock
        );
        assert_eq!(
            kind(after_close.expect_err("closed socket")),
            std::io::ErrorKind::NotFound
        );
    }

    #[test]
    fn udp_send_after_close_is_not_found() {
        // ARRANGE
        let mock = runtime();
        let spec = spec(ip_method::SocketKind::Udp);

        // ACT
        let id = block_on(Udp::open(&mock, &spec)).expect("open socket");
        block_on(Udp::close(&mock, id)).expect("close socket");
        let sent = block_on(Udp::send(&mock, id, b"nope"));

        // ASSERT
        assert_eq!(
            kind(sent.expect_err("closed socket")),
            std::io::ErrorKind::NotFound
        );
    }

    #[test]
    fn udp_open_without_endpoints_reports_none() {
        // ARRANGE
        let mock = runtime();
        let spec = spec(ip_method::SocketKind::Udp);

        // ACT
        let id = block_on(Udp::open(&mock, &spec)).expect("open socket");
        let endpoints = mock.udp_endpoints(id).expect("endpoints");

        // ASSERT
        assert_eq!(endpoints, (None, None));
    }

    #[test]
    fn socket_open_rejects_wrong_kind() {
        // ARRANGE
        let mock = runtime();
        let udp = spec(ip_method::SocketKind::Udp);
        let raw = spec(ip_method::SocketKind::RawL2);
        let icmp = spec(ip_method::SocketKind::RawIcmpv6);

        // ACT
        let packet = block_on(Packet::open(&mock, &udp));
        let icmpv6 = block_on(Icmpv6::open(&mock, &raw));
        let datagram = block_on(Udp::open(&mock, &icmp));

        // ASSERT
        for result in [packet, icmpv6, datagram] {
            assert_eq!(
                kind(result.expect_err("wrong kind")),
                std::io::ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn event_queue_delivers_in_order() {
        // ARRANGE
        let mock = runtime();
        let name = netmodel::Name::new("eth0").expect("valid name");
        let first = netmodel::LinkEvent::Up {
            name,
            id: netmodel::LinkId::new(1),
        };
        let second = netmodel::LinkEvent::Deleted {
            name,
            id: netmodel::LinkId::new(1),
        };
        mock.push_event(first.clone());
        mock.push_event(second.clone());

        // ACT
        let first_out = block_on(Events::next(&mock)).expect("first event");
        let second_out = block_on(Events::next(&mock)).expect("second event");
        let empty = block_on(Events::next(&mock));

        // ASSERT
        assert_eq!(first_out, first);
        assert_eq!(second_out, second);
        assert_eq!(
            kind(empty.expect_err("empty queue")),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn link_address_and_route_state_is_tracked() {
        // ARRANGE
        let mock = runtime();
        let name = netmodel::Name::new("eth0").expect("valid name");
        mock.set_link(link(&name, 3));
        let address = netmodel::Address {
            address: IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)),
            prefix_len: 24,
        };
        let gateway = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));

        // ACT
        block_on(Link::set_up(&mock, &name)).expect("bring link up");
        block_on(Address::add(&mock, &name, address)).expect("add address");
        block_on(Route::ensure_default(&mock, &name, gateway)).expect("ensure route");
        let link = block_on(Link::link(&mock, &name)).expect("link query");
        let listed = block_on(Address::list(&mock, &name)).expect("address list");

        // ASSERT
        assert_eq!(link.expect("known link").state(), netmodel::LinkState::Up);
        assert_eq!(listed, vec![address]);
        assert_eq!(mock.default_routes(), vec![(name, gateway)]);
    }

    #[test]
    fn set_up_leaves_carrier_untouched() {
        // ARRANGE
        let mock = runtime();
        let name = netmodel::Name::new("eth0").expect("valid name");
        mock.set_link(netmodel::Link {
            carrier: netmodel::CarrierState::Down,
            ..link(&name, 2)
        });

        // ACT
        block_on(Link::set_up(&mock, &name)).expect("bring link up");
        let updated = block_on(Link::link(&mock, &name))
            .expect("link query")
            .expect("known link");

        // ASSERT
        assert_eq!(updated.admin, netmodel::AdminState::Up);
        assert_eq!(updated.carrier, netmodel::CarrierState::Down);
    }

    #[test]
    fn socket_id_round_trips_handle_value() {
        // ARRANGE
        let id = SocketId::new(7);

        // ACT
        let value = id.get();

        // ASSERT
        assert_eq!(value, 7);
    }

    #[test]
    fn link_master_and_detach_are_tracked() {
        // ARRANGE
        let mock = runtime();
        let master = netmodel::Name::new("br0").expect("valid name");
        let port = netmodel::Name::new("eth0").expect("valid name");
        mock.set_link(link(&master, 2));
        mock.set_link(link(&port, 3));

        // ACT
        block_on(Link::set_master(&mock, &port, &master)).expect("set master");
        let attached = block_on(Link::link(&mock, &port)).expect("link query");
        let all = block_on(Link::links(&mock)).expect("link list");
        block_on(Link::detach(&mock, &port)).expect("detach port");
        let detached = block_on(Link::link(&mock, &port)).expect("link query");

        // ASSERT
        assert_eq!(
            attached.expect("port").master,
            Some(netmodel::LinkId::new(2))
        );
        assert_eq!(all.len(), 2);
        assert_eq!(detached.expect("port").master, None);
    }

    #[test]
    fn ensure_link_records_the_requested_spec() {
        // ARRANGE
        let mock = runtime();
        let bridge = netmodel::Name::new("br0").expect("valid name");
        let parent = netmodel::Name::new("eth0").expect("valid name");
        let absent = netmodel::Name::new("eth9").expect("valid name");
        let vlan = netmodel::Name::new("eth0.100").expect("valid name");
        let orphan = netmodel::Name::new("eth9.100").expect("valid name");
        let id = netmodel::VlanId::try_from(100).expect("valid id");
        let bond = netmodel::Name::new("bond0").expect("valid name");
        let unknown_bond = netmodel::Name::new("bond9").expect("valid name");
        let bond_params = netmodel::bond::Options {
            mode: netmodel::bond::Mode::ActiveBackup,
            miimon: 100,
            updelay: 200,
            downdelay: 300,
            fail_over_mac: netmodel::bond::FailOverMac::Follow,
            primary: Some(netmodel::Name::new("eno2").expect("valid name")),
            primary_reselect: netmodel::bond::PrimaryReselect::Failure,
        };
        mock.set_link(link(&parent, 2));

        // ACT
        block_on(Link::ensure_link(
            &mock,
            &bridge,
            netmodel::LinkSpec::Bridge { stp: true },
        ))
        .expect("create bridge");
        let created = mock.bridge_stp(&bridge);
        block_on(Link::ensure_link(
            &mock,
            &bridge,
            netmodel::LinkSpec::Bridge { stp: false },
        ))
        .expect("ensure existing bridge");
        let after_second_call = mock.bridge_stp(&bridge);
        let missing_parent = block_on(Link::ensure_link(
            &mock,
            &orphan,
            netmodel::LinkSpec::Vlan { parent: absent, id },
        ));
        let orphan_recorded = mock.vlan(&orphan);
        let orphan_link = block_on(Link::link(&mock, &orphan)).expect("link query");
        block_on(Link::ensure_link(
            &mock,
            &vlan,
            netmodel::LinkSpec::Vlan { parent, id },
        ))
        .expect("create vlan");
        let recorded = mock.vlan(&vlan);
        block_on(Link::ensure_link(
            &mock,
            &bond,
            netmodel::LinkSpec::Bond {
                options: bond_params,
            },
        ))
        .expect("create bond");
        let recorded_bond = mock.bond(&bond);
        let missing_bond = mock.bond(&unknown_bond);
        let bond_link = block_on(Link::link(&mock, &bond)).expect("link query");
        let links = block_on(Link::links(&mock)).expect("link list");

        // ASSERT
        assert_eq!(created, Some(true));
        assert_eq!(
            after_second_call,
            Some(true),
            "existing links are never updated"
        );
        assert_eq!(
            kind(missing_parent.expect_err("missing parent")),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(orphan_recorded, None);
        assert!(orphan_link.is_none());
        assert_eq!(recorded, Some((parent, id)));
        assert_eq!(recorded_bond, Some(bond_params));
        assert_eq!(missing_bond, None);
        let bond_link = bond_link.expect("bond link");
        assert_eq!(bond_link.kind, netmodel::LinkKind::Bond);
        assert!(bond_link.bond.is_some());
        assert_eq!(links.len(), 4);
        assert_eq!(
            links
                .iter()
                .filter(|link| link.kind != netmodel::LinkKind::Other)
                .count(),
            3
        );
    }

    #[test]
    fn ensure_link_creates_a_dummy_virtual_link() {
        // ARRANGE
        let mock = runtime();
        let name = netmodel::Name::new("dummy0").expect("valid name");

        // ACT
        block_on(Link::ensure_link(&mock, &name, netmodel::LinkSpec::Dummy)).expect("create dummy");
        let created = block_on(Link::link(&mock, &name)).expect("link query");

        // ASSERT
        let created = created.expect("dummy link");
        assert_eq!(created.kind, netmodel::LinkKind::Dummy);
        assert_eq!(created.mtu, 1500);
        assert_eq!(created.bond, None);
        assert_eq!(mock.bridge_stp(&name), None);
        assert_eq!(mock.vlan(&name), None);
        assert_eq!(mock.bond(&name), None);
    }

    #[test]
    fn set_mtu_updates_the_observed_mtu() {
        // ARRANGE
        let mock = runtime();
        let name = netmodel::Name::new("eth0").expect("valid name");
        mock.set_link(link(&name, 3));

        // ACT
        block_on(Link::set_mtu(&mock, &name, 1400)).expect("set mtu");
        let updated = block_on(Link::link(&mock, &name)).expect("link query");

        // ASSERT
        assert_eq!(updated.expect("known link").mtu, 1400);
    }

    #[test]
    fn set_mtu_requires_a_known_link() {
        // ARRANGE
        let mock = runtime();
        let unknown = netmodel::Name::new("eth9").expect("valid name");

        // ACT
        let result = block_on(Link::set_mtu(&mock, &unknown, 1400));

        // ASSERT
        assert_eq!(
            kind(result.expect_err("unknown link")),
            std::io::ErrorKind::NotFound
        );
    }

    #[test]
    fn delete_removes_the_link() {
        // ARRANGE
        let mock = runtime();
        let name = netmodel::Name::new("dummy0").expect("valid name");
        mock.set_link(link(&name, 3));

        // ACT
        block_on(Link::delete(&mock, &name)).expect("delete link");
        let remaining = block_on(Link::link(&mock, &name)).expect("link query");

        // ASSERT
        assert!(remaining.is_none());
    }

    #[test]
    fn delete_of_a_missing_link_is_a_no_op() {
        // ARRANGE
        let mock = runtime();
        let unknown = netmodel::Name::new("eth9").expect("valid name");

        // ACT
        let result = block_on(Link::delete(&mock, &unknown));

        // ASSERT
        assert!(result.is_ok(), "deleting a missing link is a no-op");
    }

    #[test]
    fn delete_clears_the_link_side_tables() {
        // ARRANGE
        let mock = runtime();
        let bridge = netmodel::Name::new("br0").expect("valid name");
        let address = netmodel::Address {
            address: IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)),
            prefix_len: 24,
        };
        block_on(Link::ensure_link(
            &mock,
            &bridge,
            netmodel::LinkSpec::Bridge { stp: true },
        ))
        .expect("create bridge");
        block_on(Address::add(&mock, &bridge, address)).expect("add address");

        // ACT
        block_on(Link::delete(&mock, &bridge)).expect("delete bridge");
        let listed = block_on(Address::list(&mock, &bridge)).expect("address list");

        // ASSERT
        assert_eq!(mock.bridge_stp(&bridge), None);
        assert_eq!(listed, Vec::new());
    }

    #[test]
    fn address_and_route_operations_require_known_link() {
        // ARRANGE
        let mock = runtime();
        let name = netmodel::Name::new("eth0").expect("valid name");
        let unknown = netmodel::Name::new("eth9").expect("valid name");
        mock.set_link(link(&name, 3));
        let address = netmodel::Address {
            address: IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)),
            prefix_len: 24,
        };
        let gateway = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));

        // ACT
        block_on(Address::add(&mock, &name, address)).expect("add address");
        block_on(Address::remove(&mock, &name, address)).expect("remove address");
        block_on(Route::ensure_default(&mock, &name, gateway)).expect("ensure route");
        block_on(Route::remove_default(&mock, &name, gateway)).expect("remove route");
        let listed = block_on(Address::list(&mock, &name)).expect("address list");
        let missing_address = block_on(Address::add(&mock, &unknown, address));
        let missing_route = block_on(Route::ensure_default(&mock, &unknown, gateway));

        // ASSERT
        assert_eq!(listed, Vec::new());
        assert_eq!(mock.default_routes(), Vec::new());
        assert_eq!(
            kind(missing_address.expect_err("unknown link")),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(
            kind(missing_route.expect_err("unknown link")),
            std::io::ErrorKind::NotFound
        );
    }

    #[test]
    fn icmpv6_close_rejects_receive() {
        // ARRANGE
        let mock = runtime();
        let spec = spec(ip_method::SocketKind::RawIcmpv6);
        let mut buf = [0_u8; 4];

        // ACT
        let id = block_on(Icmpv6::open(&mock, &spec)).expect("open socket");
        block_on(Icmpv6::close(&mock, id)).expect("close socket");
        let received = block_on(Icmpv6::recv(&mock, id, &mut buf));
        let closed_again = block_on(Icmpv6::close(&mock, id));

        // ASSERT
        assert_eq!(
            kind(received.expect_err("closed socket")),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(
            kind(closed_again.expect_err("closed socket")),
            std::io::ErrorKind::NotFound
        );
    }

    #[test]
    fn runtime_bundle_exposes_ports() {
        // ARRANGE
        let start = Instant::now();
        let mock = Mock::new(start, SystemTime::UNIX_EPOCH);
        let name = netmodel::Name::new("eth0").expect("valid name");
        mock.set_link(link(&name, 2));
        let spec = spec(ip_method::SocketKind::RawL2);

        // ACT
        assert_bundle::<Mock>();
        let observed = bundle_clock(&mock);
        let links = block_on(Runtime::link(&mock).links()).expect("list links");
        let id = block_on(Packet::open(&mock, &spec)).expect("open socket");
        let sent = block_on(Packet::send(&mock, id, &[1, 2])).expect("send frame");

        // ASSERT
        assert_eq!(observed, start);
        assert_eq!(links, vec![link(&name, 2)]);
        assert_eq!(sent, 2);
        assert_eq!(mock.sent(id).expect("sent frames"), vec![vec![1, 2]]);
    }
}
