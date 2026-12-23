//! Linux rtnetlink message builders and typed parsers that leave sequence and port numbers to the caller.

#![warn(missing_docs)]

mod carrier;
mod kind;
mod message;
pub mod parse;
pub mod reply;
pub mod request;

use netlink_packet_core::NetlinkMessage;
use netlink_packet_route::RouteNetlinkMessage;

/// The route netlink protocol message carried inside a netlink frame.
pub type Protocol = RouteNetlinkMessage;

/// A route netlink message with a finalized header.
pub type Message = NetlinkMessage<Protocol>;

#[cfg(test)]
mod tests {
    use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use netlink_packet_core::{
        NLM_F_ACK, NLM_F_CREATE, NLM_F_DUMP, NLM_F_EXCL, NLM_F_REQUEST, NetlinkPayload,
    };
    use netlink_packet_route::address::AddressAttribute;
    use netlink_packet_route::link::{
        BondFailOverMac, BondMode, BondPrimaryReselect, BridgeStpState, InfoBond, InfoBridge,
        InfoData, InfoKind, InfoVlan, LinkAttribute, LinkFlags, LinkInfo,
    };
    use netlink_packet_route::route::{RouteAddress, RouteAttribute, RouteHeader, RouteProtocol};
    use netlink_packet_route::{AddressFamily, RouteNetlinkMessage};
    use netmodel::Name;

    use super::*;
    use crate::request::*;

    const RTM_NEWLINK: u16 = 16;
    const RTM_DELLINK: u16 = 17;
    const RTM_GETLINK: u16 = 18;
    const RTM_SETLINK: u16 = 19;
    const RTM_NEWADDR: u16 = 20;
    const RTM_DELADDR: u16 = 21;
    const RTM_GETADDR: u16 = 22;
    const RTM_NEWROUTE: u16 = 24;
    const RTM_DELROUTE: u16 = 25;

    fn emitted(message: &Message) -> Vec<u8> {
        let mut buffer = vec![0_u8; message.buffer_len()];
        message.serialize(&mut buffer);
        buffer
    }

    fn inner(message: &Message) -> &RouteNetlinkMessage {
        let NetlinkPayload::InnerMessage(ref payload) = message.payload else {
            panic!("expected an inner route netlink message");
        };

        payload
    }

    #[test]
    fn get_links_golden_request() {
        // ARRANGE
        let expected = vec![
            0x20, 0x00, 0x00, 0x00, 0x12, 0x00, 0x01, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00,
        ];

        // ACT
        let message = get_links();

        // ASSERT
        assert_eq!(message.header.message_type, RTM_GETLINK);
        assert_eq!(message.header.flags, NLM_F_REQUEST | NLM_F_DUMP);
        assert_eq!(emitted(&message), expected);
    }

    #[test]
    fn get_link_requests_index() {
        // ARRANGE
        let expected = vec![
            0x20, 0x00, 0x00, 0x00, 0x12, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00,
        ];

        // ACT
        let message = get_link(7);

        // ASSERT
        assert_eq!(message.header.message_type, RTM_GETLINK);
        assert_eq!(message.header.flags, NLM_F_REQUEST);
        assert_eq!(emitted(&message), expected);
    }

    #[test]
    fn set_link_up_sets_flag_and_change_mask() {
        // ARRANGE
        let expected = vec![
            0x20, 0x00, 0x00, 0x00, 0x13, 0x00, 0x05, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00,
        ];

        // ACT
        let message = set_link_up(7);

        // ASSERT
        assert_eq!(message.header.message_type, RTM_SETLINK);
        assert_eq!(
            message.header.flags,
            NLM_F_REQUEST | NLM_F_ACK | NLM_F_EXCL | NLM_F_CREATE
        );
        assert_eq!(emitted(&message), expected);
    }

    #[test]
    fn set_link_down_clears_flag_through_change_mask() {
        // ARRANGE
        let message = set_link_down(7);
        let RouteNetlinkMessage::SetLink(ref link) = *inner(&message) else {
            panic!("expected SetLink");
        };

        // ACT / ASSERT
        assert_eq!(link.header.index, 7);
        assert!(!link.header.flags.contains(LinkFlags::Up));
        assert_eq!(link.header.change_mask, LinkFlags::Up);
    }

    #[test]
    fn set_master_attaches_controller() {
        // ARRANGE
        let message = set_master(7, 3);

        // ACT
        let RouteNetlinkMessage::SetLink(ref link) = *inner(&message) else {
            panic!("expected SetLink");
        };

        // ASSERT
        assert_eq!(link.header.index, 7);
        assert_eq!(link.attributes, vec![LinkAttribute::Controller(3)]);
    }

    #[test]
    fn detach_uses_zero_controller() {
        // ARRANGE
        let message = detach(7);

        // ACT
        let RouteNetlinkMessage::SetLink(ref link) = *inner(&message) else {
            panic!("expected SetLink");
        };

        // ASSERT
        assert_eq!(link.attributes, vec![LinkAttribute::Controller(0)]);
    }

    #[test]
    fn set_mtu_carries_the_mtu_attribute() {
        // ARRANGE
        let message = set_mtu(7, 1400);

        // ACT
        let RouteNetlinkMessage::SetLink(ref link) = *inner(&message) else {
            panic!("expected SetLink");
        };

        // ASSERT
        assert_eq!(message.header.message_type, RTM_SETLINK);
        assert_eq!(link.header.index, 7);
        assert_eq!(link.attributes, vec![LinkAttribute::Mtu(1400)]);
    }

    #[test]
    fn delete_link_requests_delete_by_index() {
        // ARRANGE
        let message = delete_link(7);

        // ACT
        let RouteNetlinkMessage::DelLink(ref link) = *inner(&message) else {
            panic!("expected DelLink");
        };

        // ASSERT
        assert_eq!(message.header.message_type, RTM_DELLINK);
        assert_eq!(message.header.flags, NLM_F_REQUEST | NLM_F_ACK);
        assert_eq!(link.header.index, 7);
    }

    #[test]
    fn create_dummy_builds_newlink_with_kind_only() {
        // ARRANGE
        let name = Name::new("dummy0").expect("valid name");

        // ACT
        let message = create_dummy(&name);

        // ASSERT
        assert_eq!(message.header.message_type, RTM_NEWLINK);
        assert_eq!(
            message.header.flags,
            NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL
        );
        let RouteNetlinkMessage::NewLink(ref link) = *inner(&message) else {
            panic!("expected NewLink");
        };
        assert_eq!(link.header.flags, LinkFlags::Up);
        assert_eq!(link.header.change_mask, LinkFlags::Up);
        assert_eq!(
            link.attributes,
            vec![
                LinkAttribute::IfName("dummy0".to_owned()),
                LinkAttribute::LinkInfo(vec![LinkInfo::Kind(InfoKind::Dummy)]),
            ]
        );
    }

    #[test]
    fn create_bridge_builds_newlink_with_kind_and_stp() {
        // ARRANGE
        let name = Name::new("br0").expect("valid name");

        // ACT
        let message = create_bridge(&name, true);

        // ASSERT
        assert_eq!(message.header.message_type, RTM_NEWLINK);
        assert_eq!(
            message.header.flags,
            NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL
        );
        let RouteNetlinkMessage::NewLink(ref link) = *inner(&message) else {
            panic!("expected NewLink");
        };
        assert_eq!(link.header.flags, LinkFlags::Up);
        assert_eq!(link.header.change_mask, LinkFlags::Up);
        assert_eq!(
            link.attributes,
            vec![
                LinkAttribute::IfName("br0".to_owned()),
                LinkAttribute::LinkInfo(vec![
                    LinkInfo::Kind(InfoKind::Bridge),
                    LinkInfo::Data(InfoData::Bridge(vec![InfoBridge::StpState(
                        BridgeStpState::KernelStp,
                    )])),
                ]),
            ]
        );
    }

    #[test]
    fn create_vlan_builds_newlink_with_kind_parent_and_id() {
        // ARRANGE
        let name = Name::new("br0.100").expect("valid name");
        let id = netmodel::VlanId::try_from(100).expect("valid id");

        // ACT
        let message = create_vlan(&name, 7, id);

        // ASSERT
        assert_eq!(message.header.message_type, RTM_NEWLINK);
        assert_eq!(
            message.header.flags,
            NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL
        );
        let RouteNetlinkMessage::NewLink(ref link) = *inner(&message) else {
            panic!("expected NewLink");
        };
        assert_eq!(link.header.flags, LinkFlags::Up);
        assert_eq!(link.header.change_mask, LinkFlags::Up);
        assert_eq!(
            link.attributes,
            vec![
                LinkAttribute::IfName("br0.100".to_owned()),
                LinkAttribute::Link(7),
                LinkAttribute::LinkInfo(vec![
                    LinkInfo::Kind(InfoKind::Vlan),
                    LinkInfo::Data(InfoData::Vlan(vec![InfoVlan::Id(100)])),
                ]),
            ]
        );
    }

    #[test]
    fn create_bond_builds_newlink_with_mode_and_monitoring() {
        // ARRANGE
        let name = Name::new("bond0").expect("valid name");
        let params = netmodel::bond::Options {
            mode: netmodel::bond::Mode::ActiveBackup,
            miimon: 100,
            updelay: 200,
            downdelay: 300,
            fail_over_mac: netmodel::bond::FailOverMac::Active,
            primary: Some(Name::new("eno2").expect("valid name")),
            primary_reselect: netmodel::bond::PrimaryReselect::Failure,
        };

        // ACT
        let message = create_bond(&name, params, Some(7));

        // ASSERT
        assert_eq!(message.header.message_type, RTM_NEWLINK);
        assert_eq!(
            message.header.flags,
            NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL
        );
        let RouteNetlinkMessage::NewLink(ref link) = *inner(&message) else {
            panic!("expected NewLink");
        };
        assert_eq!(link.header.flags, LinkFlags::Up);
        assert_eq!(link.header.change_mask, LinkFlags::Up);
        assert_eq!(
            link.attributes,
            vec![
                LinkAttribute::IfName("bond0".to_owned()),
                LinkAttribute::LinkInfo(vec![
                    LinkInfo::Kind(InfoKind::Bond),
                    LinkInfo::Data(InfoData::Bond(vec![
                        InfoBond::Mode(BondMode::ActiveBackup),
                        InfoBond::MiiMon(100),
                        InfoBond::UpDelay(200),
                        InfoBond::DownDelay(300),
                        InfoBond::FailOverMac(BondFailOverMac::Active),
                        InfoBond::Primary(7),
                        InfoBond::PrimaryReselect(BondPrimaryReselect::Failure),
                    ])),
                ]),
            ]
        );
    }

    #[test]
    fn create_bond_without_a_primary_omits_the_attribute() {
        // ARRANGE
        let name = Name::new("bond0").expect("valid name");
        let params = netmodel::bond::Options {
            primary: None,
            primary_reselect: netmodel::bond::PrimaryReselect::Better,
            ..netmodel::bond::Options::default()
        };

        // ACT
        let message = create_bond(&name, params, None);

        // ASSERT
        let RouteNetlinkMessage::NewLink(ref link) = *inner(&message) else {
            panic!("expected NewLink");
        };
        let LinkAttribute::LinkInfo(ref infos) = link.attributes[1] else {
            panic!("expected LinkInfo");
        };
        let LinkInfo::Data(InfoData::Bond(ref bond)) = infos[1] else {
            panic!("expected Bond data");
        };
        assert!(!bond.iter().any(|info| matches!(info, InfoBond::Primary(_))));
        assert_eq!(
            bond.last(),
            Some(&InfoBond::PrimaryReselect(BondPrimaryReselect::Better))
        );
    }

    #[test]
    fn create_bond_omits_delays_when_monitoring_is_disabled() {
        // ARRANGE
        let name = Name::new("bond0").expect("valid name");
        let params = netmodel::bond::Options {
            mode: netmodel::bond::Mode::ActiveBackup,
            miimon: 0,
            updelay: 250,
            downdelay: 0,
            fail_over_mac: netmodel::bond::FailOverMac::None,
            ..netmodel::bond::Options::default()
        };

        // ACT
        let message = create_bond(&name, params, None);

        // ASSERT
        let RouteNetlinkMessage::NewLink(ref link) = *inner(&message) else {
            panic!("expected NewLink");
        };
        assert_eq!(
            link.attributes,
            vec![
                LinkAttribute::IfName("bond0".to_owned()),
                LinkAttribute::LinkInfo(vec![
                    LinkInfo::Kind(InfoKind::Bond),
                    LinkInfo::Data(InfoData::Bond(vec![
                        InfoBond::Mode(BondMode::ActiveBackup),
                        InfoBond::MiiMon(0),
                        InfoBond::FailOverMac(BondFailOverMac::None),
                        InfoBond::PrimaryReselect(BondPrimaryReselect::Always),
                    ])),
                ]),
            ]
        );
    }

    #[test]
    fn create_bond_lacp_keeps_the_default_mac_policy() {
        // ARRANGE
        let name = Name::new("bond0").expect("valid name");
        let params = netmodel::bond::Options {
            mode: netmodel::bond::Mode::Lacp,
            miimon: 100,
            updelay: 0,
            downdelay: 0,
            fail_over_mac: netmodel::bond::FailOverMac::None,
            ..netmodel::bond::Options::default()
        };

        // ACT
        let message = create_bond(&name, params, None);

        // ASSERT
        let RouteNetlinkMessage::NewLink(ref link) = *inner(&message) else {
            panic!("expected NewLink");
        };
        assert_eq!(
            link.attributes,
            vec![
                LinkAttribute::IfName("bond0".to_owned()),
                LinkAttribute::LinkInfo(vec![
                    LinkInfo::Kind(InfoKind::Bond),
                    LinkInfo::Data(InfoData::Bond(vec![
                        InfoBond::Mode(BondMode::Ieee8023Ad),
                        InfoBond::MiiMon(100),
                        InfoBond::FailOverMac(BondFailOverMac::None),
                        InfoBond::PrimaryReselect(BondPrimaryReselect::Always),
                    ])),
                ]),
            ]
        );
    }

    #[test]
    fn create_bond_omits_zero_delays() {
        // ARRANGE
        let name = Name::new("bond0").expect("valid name");
        let params = netmodel::bond::Options {
            mode: netmodel::bond::Mode::ActiveBackup,
            miimon: 100,
            updelay: 0,
            downdelay: 0,
            fail_over_mac: netmodel::bond::FailOverMac::None,
            ..netmodel::bond::Options::default()
        };

        // ACT
        let message = create_bond(&name, params, None);

        // ASSERT
        let RouteNetlinkMessage::NewLink(ref link) = *inner(&message) else {
            panic!("expected NewLink");
        };
        assert_eq!(
            link.attributes,
            vec![
                LinkAttribute::IfName("bond0".to_owned()),
                LinkAttribute::LinkInfo(vec![
                    LinkInfo::Kind(InfoKind::Bond),
                    LinkInfo::Data(InfoData::Bond(vec![
                        InfoBond::Mode(BondMode::ActiveBackup),
                        InfoBond::MiiMon(100),
                        InfoBond::FailOverMac(BondFailOverMac::None),
                        InfoBond::PrimaryReselect(BondPrimaryReselect::Always),
                    ])),
                ]),
            ]
        );
    }

    #[test]
    fn create_bond_rounds_delays_down_to_miimon() {
        // ARRANGE
        let name = Name::new("bond0").expect("valid name");
        let params = netmodel::bond::Options {
            mode: netmodel::bond::Mode::ActiveBackup,
            miimon: 100,
            updelay: 250,
            downdelay: 199,
            fail_over_mac: netmodel::bond::FailOverMac::Follow,
            ..netmodel::bond::Options::default()
        };

        // ACT
        let message = create_bond(&name, params, None);

        // ASSERT
        let RouteNetlinkMessage::NewLink(ref link) = *inner(&message) else {
            panic!("expected NewLink");
        };
        assert_eq!(
            link.attributes,
            vec![
                LinkAttribute::IfName("bond0".to_owned()),
                LinkAttribute::LinkInfo(vec![
                    LinkInfo::Kind(InfoKind::Bond),
                    LinkInfo::Data(InfoData::Bond(vec![
                        InfoBond::Mode(BondMode::ActiveBackup),
                        InfoBond::MiiMon(100),
                        InfoBond::UpDelay(200),
                        InfoBond::DownDelay(100),
                        InfoBond::FailOverMac(BondFailOverMac::Follow),
                        InfoBond::PrimaryReselect(BondPrimaryReselect::Always),
                    ])),
                ]),
            ]
        );
    }

    #[test]
    fn get_addresses_requests_a_dump() {
        // ARRANGE
        let dump = NLM_F_REQUEST | NLM_F_DUMP;

        // ACT
        let message = get_addresses();

        // ASSERT
        assert_eq!(message.header.message_type, RTM_GETADDR);
        assert_eq!(message.header.flags, dump);
    }

    #[test]
    fn add_ipv4_address_builds_address_local_and_broadcast() {
        // ARRANGE
        let address = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));

        // ACT
        let message = add_address(7, address, 24);

        // ASSERT
        assert_eq!(message.header.message_type, RTM_NEWADDR);
        assert_eq!(
            message.header.flags,
            NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL
        );
        let RouteNetlinkMessage::NewAddress(ref address_message) = *inner(&message) else {
            panic!("expected NewAddress");
        };
        assert_eq!(address_message.header.index, 7);
        assert_eq!(address_message.header.family, AddressFamily::Inet);
        assert_eq!(address_message.header.prefix_len, 24);
        assert_eq!(
            address_message.attributes,
            vec![
                AddressAttribute::Address(address),
                AddressAttribute::Local(address),
                AddressAttribute::Broadcast(Ipv4Addr::new(192, 0, 2, 255)),
            ]
        );
    }

    #[test]
    fn add_ipv6_address_skips_broadcast() {
        // ARRANGE
        let address = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1));

        // ACT
        let message = add_address(7, address, 64);

        // ASSERT
        let RouteNetlinkMessage::NewAddress(ref address_message) = *inner(&message) else {
            panic!("expected NewAddress");
        };
        assert_eq!(address_message.header.family, AddressFamily::Inet6);
        assert_eq!(
            address_message.attributes,
            vec![
                AddressAttribute::Address(address),
                AddressAttribute::Local(address),
            ]
        );
    }

    #[test]
    fn add_ipv4_multicast_address_skips_link_attributes() {
        // ARRANGE
        let address = IpAddr::V4(Ipv4Addr::new(224, 0, 0, 1));

        // ACT
        let message = add_address(7, address, 4);

        // ASSERT
        let RouteNetlinkMessage::NewAddress(ref address_message) = *inner(&message) else {
            panic!("expected NewAddress");
        };
        assert_eq!(address_message.header.family, AddressFamily::Inet);
        assert_eq!(address_message.header.prefix_len, 4);
        assert_eq!(address_message.attributes, []);
    }

    #[test]
    fn remove_address_requests_delete_by_index_and_address() {
        // ARRANGE
        let address = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));

        // ACT
        let message = remove_address(7, address, 24);

        // ASSERT
        assert_eq!(message.header.message_type, RTM_DELADDR);
        assert_eq!(message.header.flags, NLM_F_REQUEST | NLM_F_ACK);
        let RouteNetlinkMessage::DelAddress(ref address_message) = *inner(&message) else {
            panic!("expected DelAddress");
        };
        assert_eq!(address_message.header.index, 7);
        assert_eq!(address_message.header.family, AddressFamily::Inet);
        assert_eq!(address_message.header.prefix_len, 24);
        assert_eq!(
            address_message.attributes,
            vec![
                AddressAttribute::Address(address),
                AddressAttribute::Local(address),
            ]
        );
    }

    #[test]
    fn remove_ipv4_address_golden_request() {
        // ARRANGE
        let expected = vec![
            0x28, 0x00, 0x00, 0x00, 0x15, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x02, 0x18, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x08, 0x00, 0x01, 0x00,
            0xc0, 0x00, 0x02, 0x0a, 0x08, 0x00, 0x02, 0x00, 0xc0, 0x00, 0x02, 0x0a,
        ];

        // ACT
        let message = remove_address(7, IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)), 24);

        // ASSERT
        assert_eq!(emitted(&message), expected);
    }

    #[test]
    fn add_ipv4_route_includes_gateway_and_output_interface() {
        // ARRANGE
        let gateway = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));

        // ACT
        let message = add_route(7, gateway);

        // ASSERT
        assert_eq!(message.header.message_type, RTM_NEWROUTE);
        assert_eq!(
            message.header.flags,
            NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL
        );
        let RouteNetlinkMessage::NewRoute(ref route) = *inner(&message) else {
            panic!("expected NewRoute");
        };
        assert_eq!(route.header.address_family, AddressFamily::Inet);
        assert_eq!(route.header.table, RouteHeader::RT_TABLE_MAIN);
        assert_eq!(route.header.protocol, RouteProtocol::Static);
        assert_eq!(
            route.attributes,
            vec![
                RouteAttribute::Gateway(RouteAddress::Inet(Ipv4Addr::new(192, 0, 2, 1))),
                RouteAttribute::Oif(7),
            ]
        );
    }

    #[test]
    fn remove_ipv6_route_requests_delete() {
        // ARRANGE
        let gateway = IpAddr::V6(Ipv6Addr::LOCALHOST);

        // ACT
        let message = remove_route(7, gateway);

        // ASSERT
        assert_eq!(message.header.message_type, RTM_DELROUTE);
        assert_eq!(message.header.flags, NLM_F_REQUEST | NLM_F_ACK);
        let RouteNetlinkMessage::DelRoute(ref route) = *inner(&message) else {
            panic!("expected DelRoute");
        };
        assert_eq!(route.header.address_family, AddressFamily::Inet6);
        assert_eq!(
            route.attributes,
            vec![
                RouteAttribute::Gateway(RouteAddress::Inet6(Ipv6Addr::LOCALHOST)),
                RouteAttribute::Oif(7),
            ]
        );
    }

    #[test]
    fn create_bridge_golden_request() {
        // ARRANGE
        let name = Name::new("br0").expect("valid name");
        let expected = vec![
            0x44, 0x00, 0x00, 0x00, 0x10, 0x00, 0x05, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x08, 0x00, 0x03, 0x00, 0x62, 0x72, 0x30, 0x00, 0x1c, 0x00,
            0x12, 0x00, 0x0b, 0x00, 0x01, 0x00, 0x62, 0x72, 0x69, 0x64, 0x67, 0x65, 0x00, 0x00,
            0x0c, 0x00, 0x02, 0x00, 0x08, 0x00, 0x05, 0x00, 0x01, 0x00, 0x00, 0x00,
        ];

        // ACT
        let message = create_bridge(&name, true);

        // ASSERT
        assert_eq!(emitted(&message), expected);
    }

    #[test]
    fn create_vlan_golden_request() {
        // ARRANGE
        let name = Name::new("br0.100").expect("valid name");
        let id = netmodel::VlanId::try_from(100).expect("valid id");
        let expected = vec![
            0x50, 0x00, 0x00, 0x00, 0x10, 0x00, 0x05, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x03, 0x00, 0x62, 0x72, 0x30, 0x2e, 0x31, 0x30,
            0x30, 0x00, 0x08, 0x00, 0x05, 0x00, 0x07, 0x00, 0x00, 0x00, 0x1c, 0x00, 0x12, 0x00,
            0x09, 0x00, 0x01, 0x00, 0x76, 0x6c, 0x61, 0x6e, 0x00, 0x00, 0x00, 0x00, 0x0c, 0x00,
            0x02, 0x00, 0x06, 0x00, 0x01, 0x00, 0x64, 0x00, 0x00, 0x00,
        ];

        // ACT
        let message = create_vlan(&name, 7, id);

        // ASSERT
        assert_eq!(emitted(&message), expected);
    }

    #[test]
    fn create_bond_golden_request() {
        // ARRANGE
        let name = Name::new("bond0").expect("valid name");
        let params = netmodel::bond::Options {
            mode: netmodel::bond::Mode::ActiveBackup,
            miimon: 100,
            updelay: 200,
            downdelay: 300,
            fail_over_mac: netmodel::bond::FailOverMac::Active,
            primary: Some(Name::new("eno2").expect("valid name")),
            primary_reselect: netmodel::bond::PrimaryReselect::Failure,
        };
        let expected = vec![
            0x78, 0x00, 0x00, 0x00, 0x10, 0x00, 0x05, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x03, 0x00, 0x62, 0x6f, 0x6e, 0x64, 0x30, 0x00,
            0x00, 0x00, 0x4c, 0x00, 0x12, 0x00, 0x09, 0x00, 0x01, 0x00, 0x62, 0x6f, 0x6e, 0x64,
            0x00, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x02, 0x00, 0x05, 0x00, 0x01, 0x00, 0x01, 0x00,
            0x00, 0x00, 0x08, 0x00, 0x03, 0x00, 0x64, 0x00, 0x00, 0x00, 0x08, 0x00, 0x04, 0x00,
            0xc8, 0x00, 0x00, 0x00, 0x08, 0x00, 0x05, 0x00, 0x2c, 0x01, 0x00, 0x00, 0x05, 0x00,
            0x0d, 0x00, 0x01, 0x00, 0x00, 0x00, 0x08, 0x00, 0x0b, 0x00, 0x07, 0x00, 0x00, 0x00,
            0x05, 0x00, 0x0c, 0x00, 0x02, 0x00, 0x00, 0x00,
        ];

        // ACT
        let message = create_bond(&name, params, Some(7));

        // ASSERT
        assert_eq!(emitted(&message), expected);
    }

    #[test]
    fn add_ipv4_address_golden_request() {
        // ARRANGE
        let expected = vec![
            0x30, 0x00, 0x00, 0x00, 0x14, 0x00, 0x05, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x02, 0x18, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x08, 0x00, 0x01, 0x00,
            0xc0, 0x00, 0x02, 0x0a, 0x08, 0x00, 0x02, 0x00, 0xc0, 0x00, 0x02, 0x0a, 0x08, 0x00,
            0x04, 0x00, 0xc0, 0x00, 0x02, 0xff,
        ];

        // ACT
        let message = add_address(7, IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)), 24);

        // ASSERT
        assert_eq!(emitted(&message), expected);
    }

    #[test]
    fn add_ipv4_route_golden_request() {
        // ARRANGE
        let expected = vec![
            0x2c, 0x00, 0x00, 0x00, 0x18, 0x00, 0x05, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0xfe, 0x04, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00,
            0x08, 0x00, 0x05, 0x00, 0xc0, 0x00, 0x02, 0x01, 0x08, 0x00, 0x04, 0x00, 0x07, 0x00,
            0x00, 0x00,
        ];

        // ACT
        let message = add_route(7, IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)));

        // ASSERT
        assert_eq!(emitted(&message), expected);
    }
}
