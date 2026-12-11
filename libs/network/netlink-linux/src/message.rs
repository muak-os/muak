//! Netlink message construction helpers shared by the public builders.

use core::net::{IpAddr, Ipv4Addr};

use netlink_packet_core::{NLM_F_ACK, NLM_F_CREATE, NLM_F_EXCL, NLM_F_REQUEST};
use netlink_packet_route::address::AddressAttribute;
use netlink_packet_route::link::{
    BondFailOverMac, BondMode, BondPrimaryReselect, InfoBond, InfoData, InfoKind, LinkAttribute,
    LinkFlags, LinkHeader, LinkInfo, LinkMessage,
};
use netlink_packet_route::route::{
    RouteAddress, RouteAttribute, RouteHeader, RouteMessage, RouteProtocol, RouteScope, RouteType,
};
use netlink_packet_route::{AddressFamily, RouteNetlinkMessage};
use netmodel::Name;

use crate::Message;

pub(crate) fn request(payload: RouteNetlinkMessage, flags: u16) -> Message {
    let mut message = Message::from(payload);
    message.header.flags = flags;
    message.finalize();

    message
}

pub(crate) const fn modify_flags() -> u16 {
    NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL
}

pub(crate) const fn ack_flags() -> u16 {
    NLM_F_REQUEST | NLM_F_ACK
}

/// Builds a create request that sets the link up and carries one `LinkInfo` kind with optional data.
pub(crate) fn create(
    name: &Name,
    parent: Option<u32>,
    kind: InfoKind,
    data: Option<InfoData>,
) -> Message {
    let mut link = LinkMessage::default();
    link.header.flags = LinkFlags::Up;
    link.header.change_mask = LinkFlags::Up;
    link.attributes
        .push(LinkAttribute::IfName(name.as_str().to_owned()));
    if let Some(parent) = parent {
        link.attributes.push(LinkAttribute::Link(parent));
    }
    let mut infos = vec![LinkInfo::Kind(kind)];
    if let Some(data) = data {
        infos.push(LinkInfo::Data(data));
    }
    link.attributes.push(LinkAttribute::LinkInfo(infos));

    request(RouteNetlinkMessage::NewLink(link), modify_flags())
}

pub(crate) fn bond(params: &netmodel::bond::Options, primary: Option<u32>) -> Vec<InfoBond> {
    let mut infos = vec![
        InfoBond::Mode(mode(params.mode)),
        InfoBond::MiiMon(params.miimon),
    ];
    let updelay = round_delay(params.updelay, params.miimon);
    if params.miimon > 0 && updelay > 0 {
        infos.push(InfoBond::UpDelay(updelay));
    }
    let downdelay = round_delay(params.downdelay, params.miimon);
    if params.miimon > 0 && downdelay > 0 {
        infos.push(InfoBond::DownDelay(downdelay));
    }
    infos.push(InfoBond::FailOverMac(fail_over_mac(params.fail_over_mac)));
    if let Some(index) = primary {
        infos.push(InfoBond::Primary(index));
    }
    infos.push(InfoBond::PrimaryReselect(primary_reselect(
        params.primary_reselect,
    )));

    infos
}

pub(crate) fn push_ipv4_address(
    attributes: &mut Vec<AddressAttribute>,
    address: Ipv4Addr,
    prefix_len: u8,
) {
    if address.is_multicast() {
        return;
    }

    attributes.push(AddressAttribute::Address(address.into()));
    attributes.push(AddressAttribute::Local(address.into()));
    if prefix_len < 31 {
        let broadcast = Ipv4Addr::from(u32::from(address) | (0xffff_ffff_u32 >> prefix_len));
        attributes.push(AddressAttribute::Broadcast(broadcast));
    }
}

pub(crate) fn link(index: u32) -> LinkMessage {
    let mut message = LinkMessage::default();
    message.header = LinkHeader {
        index,
        ..LinkHeader::default()
    };

    message
}

pub(crate) fn route(index: u32, gateway: IpAddr) -> RouteMessage {
    let mut message = RouteMessage::default();
    message.header.table = RouteHeader::RT_TABLE_MAIN;
    message.header.protocol = RouteProtocol::Static;
    message.header.scope = RouteScope::Universe;
    message.header.kind = RouteType::Unicast;

    match gateway {
        IpAddr::V4(gateway) => {
            message.header.address_family = AddressFamily::Inet;
            message
                .attributes
                .push(RouteAttribute::Gateway(RouteAddress::Inet(gateway)));
        }
        IpAddr::V6(gateway) => {
            message.header.address_family = AddressFamily::Inet6;
            message
                .attributes
                .push(RouteAttribute::Gateway(RouteAddress::Inet6(gateway)));
        }
    }
    message.attributes.push(RouteAttribute::Oif(index));

    message
}

const fn round_delay(delay: u32, miimon: u32) -> u32 {
    match delay.checked_rem(miimon) {
        Some(remainder) => delay.saturating_sub(remainder),
        None => delay,
    }
}

const fn mode(value: netmodel::bond::Mode) -> BondMode {
    match value {
        netmodel::bond::Mode::ActiveBackup => BondMode::ActiveBackup,
        netmodel::bond::Mode::Lacp => BondMode::Ieee8023Ad,
    }
}

const fn fail_over_mac(policy: netmodel::bond::FailOverMac) -> BondFailOverMac {
    match policy {
        netmodel::bond::FailOverMac::None => BondFailOverMac::None,
        netmodel::bond::FailOverMac::Active => BondFailOverMac::Active,
        netmodel::bond::FailOverMac::Follow => BondFailOverMac::Follow,
    }
}

const fn primary_reselect(policy: netmodel::bond::PrimaryReselect) -> BondPrimaryReselect {
    match policy {
        netmodel::bond::PrimaryReselect::Always => BondPrimaryReselect::Always,
        netmodel::bond::PrimaryReselect::Better => BondPrimaryReselect::Better,
        netmodel::bond::PrimaryReselect::Failure => BondPrimaryReselect::Failure,
    }
}
