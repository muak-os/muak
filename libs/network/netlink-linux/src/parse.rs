//! Parsing of route netlink messages into domain values.

use core::net::IpAddr;

use mac::Mac;
use netlink_packet_core::NetlinkPayload;
use netlink_packet_route::RouteNetlinkMessage;
use netlink_packet_route::address::AddressAttribute;
use netlink_packet_route::link::{InfoBond, InfoData, LinkAttribute, LinkInfo, LinkMessage};
use netmodel::{Address, Link, LinkEvent, LinkId, LinkState, Name, bond};

use crate::{Message, carrier, kind};

const DEFAULT_MTU: u32 = 1500;

/// Parses a link snapshot from a link reply message.
#[must_use = "the parsed link must be stored or forwarded"]
pub fn link(message: &Message) -> Option<Link> {
    link_reply(inner(message)?)
}

/// Parses an assigned address from an address reply message.
#[must_use = "the parsed address must be stored or forwarded"]
pub fn address(message: &Message) -> Option<Address> {
    address_reply(inner(message)?)
}

/// Parses the link index and assigned address from an address reply message.
#[must_use = "the parsed index and address must be stored or forwarded"]
pub fn address_index(message: &Message) -> Option<(u32, Address)> {
    let inner = inner(message)?;
    let (RouteNetlinkMessage::NewAddress(ref reply) | RouteNetlinkMessage::GetAddress(ref reply)) =
        *inner
    else {
        return None;
    };

    Some((reply.header.index, address_reply(inner)?))
}

/// Parses link lifecycle events from a route netlink notification.
#[must_use = "the parsed event must be dispatched or dropped intentionally"]
pub fn event(message: &Message, previous: Option<LinkState>) -> Option<LinkEvent> {
    event_reply(inner(message)?, previous)
}

/// Returns the removed link identifier from a link deletion notification.
#[must_use = "the removed link identifier must be stored or dropped intentionally"]
pub fn deleted_link(message: &Message) -> Option<LinkId> {
    let RouteNetlinkMessage::DelLink(ref message) = *inner(message)? else {
        return None;
    };

    Some(LinkId::new(message.header.index))
}

const fn inner(message: &Message) -> Option<&RouteNetlinkMessage> {
    let NetlinkPayload::InnerMessage(ref reply) = message.payload else {
        return None;
    };

    Some(reply)
}

fn link_reply(message: &RouteNetlinkMessage) -> Option<Link> {
    let (RouteNetlinkMessage::NewLink(ref message) | RouteNetlinkMessage::GetLink(ref message)) =
        *message
    else {
        return None;
    };

    let (admin, carrier) = carrier::parts(message);
    let name = link_name(message)?;
    let kind = kind::resolve(message, name.as_str());

    Some(Link {
        name,
        id: LinkId::new(message.header.index),
        mac: link_mac(message),
        mtu: link_mtu(message),
        admin,
        carrier,
        kind,
        master: link_master(message),
        bond: link_bond(message),
    })
}

fn address_reply(message: &RouteNetlinkMessage) -> Option<Address> {
    let (RouteNetlinkMessage::NewAddress(ref message)
    | RouteNetlinkMessage::GetAddress(ref message)) = *message
    else {
        return None;
    };

    let address = message.attributes.iter().find_map(address_attribute)?;

    Some(Address {
        address,
        prefix_len: message.header.prefix_len,
    })
}

fn event_reply(message: &RouteNetlinkMessage, previous: Option<LinkState>) -> Option<LinkEvent> {
    if let RouteNetlinkMessage::DelLink(ref message) = *message {
        return Some(LinkEvent::Deleted {
            name: link_name(message)?,
            id: LinkId::new(message.header.index),
        });
    }

    let RouteNetlinkMessage::NewLink(ref message) = *message else {
        return None;
    };
    let name = link_name(message)?;
    let id = LinkId::new(message.header.index);
    let Some(previous) = previous else {
        return Some(LinkEvent::Added {
            name,
            id,
            mac: Mac::new(link_mac_array(message)?),
        });
    };

    carrier_event(previous, message, name, id)
}

fn carrier_event(
    previous: LinkState,
    message: &LinkMessage,
    name: Name,
    id: LinkId,
) -> Option<LinkEvent> {
    let current = carrier::state(message);

    match (previous.has_carrier(), current.has_carrier()) {
        (false, true) => Some(LinkEvent::Up { name, id }),
        (true, false) => Some(LinkEvent::Down { name, id }),
        (false, false) | (true, true) => None,
    }
}

fn link_name(message: &LinkMessage) -> Option<Name> {
    message.attributes.iter().find_map(|attribute| {
        let LinkAttribute::IfName(ref name) = *attribute else {
            return None;
        };
        Name::new(name).ok()
    })
}

fn link_mac_array(message: &LinkMessage) -> Option<[u8; 6]> {
    message.attributes.iter().find_map(|attribute| {
        let LinkAttribute::Address(ref bytes) = *attribute else {
            return None;
        };
        <[u8; 6]>::try_from(bytes.as_slice()).ok()
    })
}

fn link_mac(message: &LinkMessage) -> Mac {
    link_mac_array(message).map_or_else(Mac::default, Mac::new)
}

fn link_mtu(message: &LinkMessage) -> u32 {
    message
        .attributes
        .iter()
        .find_map(|attribute| {
            let LinkAttribute::Mtu(mtu) = *attribute else {
                return None;
            };
            Some(mtu)
        })
        .unwrap_or(DEFAULT_MTU)
}

fn link_master(message: &LinkMessage) -> Option<LinkId> {
    message.attributes.iter().find_map(|attribute| {
        let LinkAttribute::Controller(ref master) = *attribute else {
            return None;
        };
        (*master != 0).then_some(LinkId::new(*master))
    })
}

fn link_bond(message: &LinkMessage) -> Option<bond::State> {
    let entries = message.attributes.iter().find_map(bond_entries)?;

    Some(bond::State {
        active: active_port(entries),
    })
}

fn bond_entries(attribute: &LinkAttribute) -> Option<&[InfoBond]> {
    let LinkAttribute::LinkInfo(ref infos) = *attribute else {
        return None;
    };

    infos.iter().find_map(|info| {
        let LinkInfo::Data(InfoData::Bond(ref entries)) = *info else {
            return None;
        };
        Some(entries.as_slice())
    })
}

fn active_port(entries: &[InfoBond]) -> Option<LinkId> {
    entries.iter().find_map(|entry| {
        let InfoBond::ActivePort(index) = *entry else {
            return None;
        };
        (index != 0).then_some(LinkId::new(index))
    })
}

const fn address_attribute(attribute: &AddressAttribute) -> Option<IpAddr> {
    let AddressAttribute::Address(ref address) = *attribute else {
        return None;
    };

    Some(*address)
}

#[cfg(test)]
mod tests {
    use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use mac::Mac;
    use netlink_packet_route::address::{AddressAttribute, AddressMessage};
    use netlink_packet_route::link::{
        InfoBond, InfoData, InfoKind, LinkAttribute, LinkFlags, LinkInfo, LinkMessage,
        State as OperState,
    };
    use netlink_packet_route::route::RouteMessage;
    use netlink_packet_route::{AddressFamily, RouteNetlinkMessage};
    use netmodel::{
        Address, AdminState, CarrierState, Link, LinkEvent, LinkId, LinkKind, LinkState,
    };

    use super::*;

    fn link(message: &RouteNetlinkMessage) -> Option<Link> {
        link_reply(message)
    }

    fn address(message: &RouteNetlinkMessage) -> Option<Address> {
        address_reply(message)
    }

    fn event(message: &RouteNetlinkMessage, previous: Option<LinkState>) -> Option<LinkEvent> {
        event_reply(message, previous)
    }

    fn address_index(message: &RouteNetlinkMessage) -> Option<(u32, Address)> {
        super::address_index(&Message::from(message.clone()))
    }

    fn link_message(
        index: u32,
        name: &str,
        flags: LinkFlags,
        change_mask: LinkFlags,
    ) -> LinkMessage {
        let mut message = LinkMessage::default();
        message.header.index = index;
        message.header.flags = flags;
        message.header.change_mask = change_mask;
        message
            .attributes
            .push(LinkAttribute::IfName(name.to_owned()));

        message
    }

    fn link_message_with_state(
        index: u32,
        name: &str,
        flags: LinkFlags,
        operstate: Option<OperState>,
        carrier: Option<u8>,
    ) -> RouteNetlinkMessage {
        let mut message = link_message(index, name, flags, LinkFlags::empty());
        if let Some(operstate) = operstate {
            message.attributes.push(LinkAttribute::OperState(operstate));
        }
        if let Some(carrier) = carrier {
            message.attributes.push(LinkAttribute::Carrier(carrier));
        }

        RouteNetlinkMessage::NewLink(message)
    }

    fn address_message(index: u32, address: IpAddr, prefix_len: u8) -> AddressMessage {
        let mut message = AddressMessage::default();
        message.header.index = index;
        message.header.prefix_len = prefix_len;
        message.header.family = if address.is_ipv4() {
            AddressFamily::Inet
        } else {
            AddressFamily::Inet6
        };
        message.attributes.push(AddressAttribute::Address(address));

        message
    }

    #[test]
    fn parse_link_reads_domain_snapshot() {
        // ARRANGE
        let mut message = link_message(
            7,
            "eth0",
            LinkFlags::Up | LinkFlags::LowerUp,
            LinkFlags::empty(),
        );
        message
            .attributes
            .push(LinkAttribute::Address(vec![1, 2, 3, 4, 5, 6]));
        message.attributes.push(LinkAttribute::Mtu(1400));
        message.attributes.push(LinkAttribute::Controller(3));
        message
            .attributes
            .push(LinkAttribute::LinkInfo(vec![LinkInfo::Kind(
                InfoKind::Veth,
            )]));
        message
            .attributes
            .push(LinkAttribute::OperState(OperState::Up));
        let message = RouteNetlinkMessage::NewLink(message);

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(
            parsed,
            Some(Link {
                name: "eth0".parse().expect("valid name"),
                id: LinkId::new(7),
                mac: Mac::new([1, 2, 3, 4, 5, 6]),
                mtu: 1400,
                admin: AdminState::Up,
                carrier: CarrierState::Up,
                kind: LinkKind::Virtual,
                master: Some(LinkId::new(3)),
                bond: None,
            })
        );
    }

    #[test]
    fn parse_link_defaults_missing_mtu_to_1500() {
        // ARRANGE
        let message = RouteNetlinkMessage::NewLink(link_message(
            7,
            "eth0",
            LinkFlags::Up,
            LinkFlags::empty(),
        ));

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(parsed.map(|link| link.mtu), Some(1500));
    }

    #[test]
    fn parse_link_reports_the_bond_active_port() {
        // ARRANGE
        let mut message = link_message(4, "bond0", LinkFlags::Up, LinkFlags::empty());
        message.attributes.push(LinkAttribute::LinkInfo(vec![
            LinkInfo::Kind(InfoKind::Bond),
            LinkInfo::Data(InfoData::Bond(vec![InfoBond::ActivePort(7)])),
        ]));
        let message = RouteNetlinkMessage::NewLink(message);

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(
            parsed.and_then(|link| link.bond),
            Some(bond::State {
                active: Some(LinkId::new(7)),
            })
        );
    }

    #[test]
    fn parse_link_reports_a_bond_without_an_active_port() {
        // ARRANGE
        let mut message = link_message(4, "bond0", LinkFlags::Up, LinkFlags::empty());
        message.attributes.push(LinkAttribute::LinkInfo(vec![
            LinkInfo::Kind(InfoKind::Bond),
            LinkInfo::Data(InfoData::Bond(Vec::new())),
        ]));
        let message = RouteNetlinkMessage::NewLink(message);

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(
            parsed.and_then(|link| link.bond),
            Some(bond::State { active: None })
        );
    }

    #[test]
    fn parse_link_treats_a_zero_active_port_as_none() {
        // ARRANGE
        let mut message = link_message(4, "bond0", LinkFlags::Up, LinkFlags::empty());
        message.attributes.push(LinkAttribute::LinkInfo(vec![
            LinkInfo::Kind(InfoKind::Bond),
            LinkInfo::Data(InfoData::Bond(vec![InfoBond::ActivePort(0)])),
        ]));
        let message = RouteNetlinkMessage::NewLink(message);

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(
            parsed.and_then(|link| link.bond),
            Some(bond::State { active: None })
        );
    }

    #[test]
    fn parse_link_ignores_bond_state_for_other_links() {
        // ARRANGE
        let mut message = link_message(5, "eth0", LinkFlags::Up, LinkFlags::empty());
        message
            .attributes
            .push(LinkAttribute::LinkInfo(vec![LinkInfo::Kind(
                InfoKind::Veth,
            )]));
        let message = RouteNetlinkMessage::NewLink(message);

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(parsed.and_then(|link| link.bond), None);
    }

    #[test]
    fn parse_link_maps_admin_and_carrier_flags() {
        // ARRANGE
        let admin_down = RouteNetlinkMessage::NewLink(link_message(
            1,
            "eth0",
            LinkFlags::empty(),
            LinkFlags::empty(),
        ));
        let no_carrier = RouteNetlinkMessage::NewLink(link_message(
            2,
            "eth1",
            LinkFlags::Up,
            LinkFlags::empty(),
        ));

        // ACT
        let down = link(&admin_down);
        let carrier = link(&no_carrier);

        // ASSERT
        assert_eq!(down.map(|link| link.state()), Some(LinkState::Down));
        assert_eq!(carrier.map(|link| link.state()), Some(LinkState::NoCarrier));
    }

    #[test]
    fn parse_link_admin_down_wins_over_operstate_up() {
        // ARRANGE
        let message =
            link_message_with_state(1, "eth0", LinkFlags::empty(), Some(OperState::Up), None);

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(parsed.map(|link| link.state()), Some(LinkState::Down));
    }

    #[test]
    fn parse_link_operstate_up_wins_over_missing_lower_up() {
        // ARRANGE
        let message = link_message_with_state(1, "eth0", LinkFlags::Up, Some(OperState::Up), None);

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(parsed.map(|link| link.state()), Some(LinkState::Up));
    }

    #[test]
    fn parse_link_operstate_down_wins_over_lower_up_flags() {
        // ARRANGE
        let message = link_message_with_state(
            1,
            "eth0",
            LinkFlags::Up | LinkFlags::LowerUp | LinkFlags::Running,
            Some(OperState::Down),
            Some(1),
        );

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(parsed.map(|link| link.state()), Some(LinkState::NoCarrier));
    }

    #[test]
    fn parse_link_operstate_dormant_becomes_dormant() {
        // ARRANGE
        let message = link_message_with_state(
            1,
            "eth0",
            LinkFlags::Up | LinkFlags::Dormant,
            Some(OperState::Dormant),
            Some(1),
        );

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(parsed.map(|link| link.state()), Some(LinkState::Dormant));
    }

    #[test]
    fn parse_link_unknown_operstate_falls_back_to_lower_up_and_running() {
        // ARRANGE
        let message = link_message_with_state(
            1,
            "eth0",
            LinkFlags::Up | LinkFlags::LowerUp | LinkFlags::Running,
            Some(OperState::Unknown),
            None,
        );

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(parsed.map(|link| link.state()), Some(LinkState::Up));
    }

    #[test]
    fn parse_link_missing_operstate_falls_back_to_ifla_carrier() {
        // ARRANGE
        let up = link_message_with_state(1, "eth0", LinkFlags::Up, None, Some(1));
        let down = link_message_with_state(2, "eth1", LinkFlags::Up, None, Some(0));

        // ACT
        let parsed_up = link(&up);
        let parsed_down = link(&down);

        // ASSERT
        assert_eq!(parsed_up.map(|link| link.state()), Some(LinkState::Up));
        assert_eq!(
            parsed_down.map(|link| link.state()),
            Some(LinkState::NoCarrier)
        );
    }

    #[test]
    fn parse_link_unknown_operstate_falls_back_to_dormant_flag() {
        // ARRANGE
        let message = link_message_with_state(
            1,
            "eth0",
            LinkFlags::Up | LinkFlags::Dormant,
            Some(OperState::Unknown),
            None,
        );

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(parsed.map(|link| link.state()), Some(LinkState::Dormant));
    }

    #[test]
    fn parse_link_missing_state_reports_no_carrier() {
        // ARRANGE
        let message = link_message_with_state(1, "eth0", LinkFlags::Up, None, None);

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(parsed.map(|link| link.state()), Some(LinkState::NoCarrier));
    }

    #[test]
    fn parse_link_rejects_other_messages_and_missing_name() {
        // ARRANGE
        let other = RouteNetlinkMessage::GetRoute(RouteMessage::default());
        let unnamed = RouteNetlinkMessage::NewLink(LinkMessage::default());

        // ACT / ASSERT
        assert!(link(&other).is_none());
        assert!(link(&unnamed).is_none());
    }

    #[test]
    fn parse_address_reads_address_and_prefix() {
        // ARRANGE
        let message = RouteNetlinkMessage::NewAddress(address_message(
            7,
            IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)),
            24,
        ));

        // ACT
        let parsed = address(&message);

        // ASSERT
        assert_eq!(
            parsed,
            Some(Address {
                address: IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)),
                prefix_len: 24,
            })
        );
    }

    #[test]
    fn parse_address_index_reads_index_and_address() {
        // ARRANGE
        let message = RouteNetlinkMessage::GetAddress(address_message(
            5,
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            128,
        ));
        let expected = (
            5,
            Address {
                address: IpAddr::V6(Ipv6Addr::LOCALHOST),
                prefix_len: 128,
            },
        );

        // ACT
        let parsed = address_index(&message);

        // ASSERT
        assert_eq!(parsed, Some(expected));
    }

    #[test]
    fn parse_address_index_reads_new_address_replies() {
        // ARRANGE
        let message = RouteNetlinkMessage::NewAddress(address_message(
            9,
            IpAddr::V4(Ipv4Addr::new(198, 51, 100, 2)),
            24,
        ));

        // ACT
        let parsed = address_index(&message);

        // ASSERT
        assert_eq!(
            parsed,
            Some((
                9,
                Address {
                    address: IpAddr::V4(Ipv4Addr::new(198, 51, 100, 2)),
                    prefix_len: 24,
                },
            ))
        );
    }

    #[test]
    fn parse_address_index_rejects_non_address_messages() {
        // ARRANGE
        let message = RouteNetlinkMessage::NewLink(LinkMessage::default());

        // ACT
        let parsed = address_index(&message);

        // ASSERT
        assert_eq!(parsed, None);
    }

    #[test]
    fn parse_event_emits_added_for_unknown_link() {
        // ARRANGE
        let mut message = link_message(7, "eth0", LinkFlags::empty(), LinkFlags::all());
        message
            .attributes
            .push(LinkAttribute::Address(vec![1, 2, 3, 4, 5, 6]));
        let message = RouteNetlinkMessage::NewLink(message);

        // ACT
        let parsed = event(&message, None);

        // ASSERT
        assert_eq!(
            parsed,
            Some(LinkEvent::Added {
                name: "eth0".parse().expect("valid name"),
                id: LinkId::new(7),
                mac: Mac::new([1, 2, 3, 4, 5, 6]),
            })
        );
    }

    #[test]
    fn parse_event_emits_deleted_for_del_link() {
        // ARRANGE
        let message = RouteNetlinkMessage::DelLink(link_message(
            7,
            "eth0",
            LinkFlags::empty(),
            LinkFlags::empty(),
        ));

        // ACT
        let parsed = event(&message, Some(LinkState::Up));

        // ASSERT
        assert_eq!(
            parsed,
            Some(LinkEvent::Deleted {
                name: "eth0".parse().expect("valid name"),
                id: LinkId::new(7),
            })
        );
    }

    #[test]
    fn parse_event_emits_up_on_carrier_gain() {
        // ARRANGE
        let message = RouteNetlinkMessage::NewLink(link_message(
            7,
            "eth0",
            LinkFlags::Up | LinkFlags::LowerUp | LinkFlags::Running,
            LinkFlags::LowerUp,
        ));

        // ACT
        let parsed = event(&message, Some(LinkState::NoCarrier));

        // ASSERT
        assert_eq!(
            parsed,
            Some(LinkEvent::Up {
                name: "eth0".parse().expect("valid name"),
                id: LinkId::new(7),
            })
        );
    }

    #[test]
    fn parse_event_emits_down_on_carrier_loss() {
        // ARRANGE
        let message = RouteNetlinkMessage::NewLink(link_message(
            7,
            "eth0",
            LinkFlags::Up,
            LinkFlags::empty(),
        ));

        // ACT
        let parsed = event(&message, Some(LinkState::Up));

        // ASSERT
        assert_eq!(
            parsed,
            Some(LinkEvent::Down {
                name: "eth0".parse().expect("valid name"),
                id: LinkId::new(7),
            })
        );
    }

    #[test]
    fn parse_event_ignores_unchanged_carrier_for_known_link() {
        // ARRANGE
        let present = RouteNetlinkMessage::NewLink(link_message(
            7,
            "eth0",
            LinkFlags::Up | LinkFlags::LowerUp | LinkFlags::Running,
            LinkFlags::empty(),
        ));
        let absent = RouteNetlinkMessage::NewLink(link_message(
            7,
            "eth0",
            LinkFlags::Up,
            LinkFlags::empty(),
        ));

        // ACT
        let unchanged_present = event(&present, Some(LinkState::Up));
        let unchanged_absent = event(&absent, Some(LinkState::Down));

        // ASSERT
        assert!(unchanged_present.is_none());
        assert!(unchanged_absent.is_none());
    }

    #[test]
    fn parse_event_emits_up_across_a_dormant_transition() {
        // ARRANGE
        let message = link_message_with_state(7, "eth0", LinkFlags::Up, Some(OperState::Up), None);

        // ACT
        let parsed = event(&message, Some(LinkState::Dormant));

        // ASSERT
        assert_eq!(
            parsed,
            Some(LinkEvent::Up {
                name: "eth0".parse().expect("valid name"),
                id: LinkId::new(7),
            })
        );
    }

    #[test]
    fn parse_event_emits_down_across_an_admin_transition() {
        // ARRANGE
        let message =
            link_message_with_state(7, "eth0", LinkFlags::empty(), Some(OperState::Up), None);

        // ACT
        let parsed = event(&message, Some(LinkState::Up));

        // ASSERT
        assert_eq!(
            parsed,
            Some(LinkEvent::Down {
                name: "eth0".parse().expect("valid name"),
                id: LinkId::new(7),
            })
        );
    }

    #[test]
    fn parse_event_ignores_unchanged_dormant_carrier() {
        // ARRANGE
        let message = link_message_with_state(
            7,
            "eth0",
            LinkFlags::Up | LinkFlags::Dormant,
            Some(OperState::Dormant),
            None,
        );

        // ACT
        let parsed = event(&message, Some(LinkState::Dormant));

        // ASSERT
        assert!(parsed.is_none());
    }

    #[test]
    fn parse_event_ignores_other_messages() {
        // ARRANGE
        let message = RouteNetlinkMessage::NewRoute(RouteMessage::default());

        // ACT / ASSERT
        assert!(event(&message, None).is_none());
    }

    #[test]
    fn parse_link_classifies_wired_names_as_ethernet() {
        // ARRANGE
        let names = ["eth0", "enp3s0f0", "ens18", "eno1", "end0"];

        // ACT / ASSERT
        for name in names {
            let message = RouteNetlinkMessage::NewLink(link_message(
                1,
                name,
                LinkFlags::Up,
                LinkFlags::empty(),
            ));
            assert_eq!(
                link(&message).map(|link| link.kind),
                Some(LinkKind::Ethernet),
                "{name}"
            );
        }
    }

    #[test]
    fn parse_link_classifies_loopback_wireless_and_unknown_names() {
        // ARRANGE
        let cases = [
            ("lo", LinkKind::Loopback),
            ("wlan0", LinkKind::Wireless),
            ("wlp2s0", LinkKind::Wireless),
            ("veth0", LinkKind::Other),
            ("docker0", LinkKind::Other),
        ];

        // ACT / ASSERT
        for (name, expected) in cases {
            let message = RouteNetlinkMessage::NewLink(link_message(
                1,
                name,
                LinkFlags::Up,
                LinkFlags::empty(),
            ));
            assert_eq!(
                link(&message).map(|link| link.kind),
                Some(expected),
                "{name}"
            );
        }
    }

    #[test]
    fn parse_link_maps_link_info_kinds_to_domain_kinds() {
        // ARRANGE
        let cases = [
            (InfoKind::Bond, LinkKind::Bond),
            (InfoKind::Bridge, LinkKind::Bridge),
            (InfoKind::Vlan, LinkKind::Vlan),
            (InfoKind::Dummy, LinkKind::Dummy),
            (InfoKind::Veth, LinkKind::Virtual),
            (InfoKind::Vxlan, LinkKind::Tunnel),
            (InfoKind::IpIp, LinkKind::Tunnel),
        ];

        // ACT / ASSERT
        for (info, expected) in cases {
            let mut message = link_message(1, "eth0", LinkFlags::Up, LinkFlags::empty());
            message
                .attributes
                .push(LinkAttribute::LinkInfo(vec![LinkInfo::Kind(info)]));
            let message = RouteNetlinkMessage::NewLink(message);
            assert_eq!(link(&message).map(|link| link.kind), Some(expected));
        }
    }

    #[test]
    fn parse_link_scans_all_link_info_attributes_for_kind() {
        // ARRANGE
        let mut message = link_message(1, "eth0", LinkFlags::Up, LinkFlags::empty());
        message
            .attributes
            .push(LinkAttribute::LinkInfo(vec![LinkInfo::Data(
                InfoData::Bond(Vec::new()),
            )]));
        message
            .attributes
            .push(LinkAttribute::LinkInfo(vec![LinkInfo::Kind(
                InfoKind::Veth,
            )]));
        let message = RouteNetlinkMessage::NewLink(message);

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(parsed.map(|link| link.kind), Some(LinkKind::Virtual));
    }

    #[test]
    fn parse_link_never_classifies_virtual_kinds_as_ethernet() {
        // ARRANGE
        let mut message = link_message(1, "eth0", LinkFlags::Up, LinkFlags::empty());
        message
            .attributes
            .push(LinkAttribute::LinkInfo(vec![LinkInfo::Kind(
                InfoKind::Other("custom".to_owned()),
            )]));
        let message = RouteNetlinkMessage::NewLink(message);

        // ACT
        let parsed = link(&message);

        // ASSERT
        assert_eq!(parsed.map(|link| link.kind), Some(LinkKind::Virtual));
    }

    #[test]
    fn public_parsers_read_wrapped_messages() {
        // ARRANGE
        let reply = RouteNetlinkMessage::NewLink(link_message(
            7,
            "eth0",
            LinkFlags::Up,
            LinkFlags::empty(),
        ));
        let message = Message::from(reply);

        // ACT
        let parsed = super::link(&message);

        // ASSERT
        assert_eq!(parsed.map(|link| link.id), Some(LinkId::new(7)));
    }

    #[test]
    fn public_event_parser_reads_wrapped_notifications() {
        // ARRANGE
        let reply = RouteNetlinkMessage::DelLink(link_message(
            7,
            "eth0",
            LinkFlags::empty(),
            LinkFlags::empty(),
        ));
        let message = Message::from(reply);

        // ACT
        let parsed = super::event(&message, None);

        // ASSERT
        assert_eq!(
            parsed,
            Some(LinkEvent::Deleted {
                name: "eth0".parse().expect("valid name"),
                id: LinkId::new(7),
            })
        );
    }

    #[test]
    fn public_address_parsers_read_wrapped_replies() {
        // ARRANGE
        let reply = RouteNetlinkMessage::NewAddress(address_message(
            7,
            IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)),
            24,
        ));
        let message = Message::from(reply);

        // ACT
        let parsed = super::address(&message);
        let indexed = super::address_index(&message);

        // ASSERT
        let expected = Address {
            address: IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)),
            prefix_len: 24,
        };
        assert_eq!(parsed, Some(expected));
        assert_eq!(indexed, Some((7, expected)));
    }

    #[test]
    fn public_deleted_link_reports_the_removed_index() {
        // ARRANGE
        let deleted = Message::from(RouteNetlinkMessage::DelLink(link_message(
            7,
            "eth0",
            LinkFlags::empty(),
            LinkFlags::empty(),
        )));
        let updated = Message::from(RouteNetlinkMessage::NewLink(link_message(
            7,
            "eth0",
            LinkFlags::empty(),
            LinkFlags::empty(),
        )));

        // ACT
        let removed = deleted_link(&deleted);
        let kept = deleted_link(&updated);

        // ASSERT
        assert_eq!(removed, Some(LinkId::new(7)));
        assert_eq!(kept, None);
    }
}
