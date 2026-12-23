//! Public route netlink request builders.

use core::net::IpAddr;

use netlink_packet_core::{NLM_F_DUMP, NLM_F_REQUEST};
use netlink_packet_route::address::{AddressAttribute, AddressMessage};
use netlink_packet_route::link::{
    BridgeStpState, InfoBridge, InfoData, InfoKind, InfoVlan, LinkAttribute, LinkFlags, LinkMessage,
};
use netlink_packet_route::{AddressFamily, RouteNetlinkMessage};
use netmodel::Name;

use crate::{Message, message};

/// Builds a dump request for every link.
#[must_use = "the request must be sent or stored"]
pub fn get_links() -> Message {
    message::request(
        RouteNetlinkMessage::GetLink(LinkMessage::default()),
        NLM_F_REQUEST | NLM_F_DUMP,
    )
}

/// Builds a request for a single link identified by its kernel index.
#[must_use = "the request must be sent or stored"]
pub fn get_link(index: u32) -> Message {
    message::request(
        RouteNetlinkMessage::GetLink(message::link(index)),
        NLM_F_REQUEST,
    )
}

/// Builds a request that sets the `IFF_UP` flag on the link.
#[must_use = "the request must be sent or stored"]
pub fn set_link_up(index: u32) -> Message {
    let mut link = message::link(index);
    link.header.flags = LinkFlags::Up;
    link.header.change_mask = LinkFlags::Up;

    message::request(RouteNetlinkMessage::SetLink(link), message::modify_flags())
}

/// Builds a request that clears the `IFF_UP` flag on the link.
#[must_use = "the request must be sent or stored"]
pub fn set_link_down(index: u32) -> Message {
    let mut link = message::link(index);
    link.header.change_mask = LinkFlags::Up;

    message::request(RouteNetlinkMessage::SetLink(link), message::modify_flags())
}

/// Builds a request that sets the maximum transmission unit of the link at `index`.
#[must_use = "the request must be sent or stored"]
pub fn set_mtu(index: u32, mtu: u32) -> Message {
    let mut link = message::link(index);
    link.attributes.push(LinkAttribute::Mtu(mtu));

    message::request(RouteNetlinkMessage::SetLink(link), message::modify_flags())
}

/// Builds a request that attaches a slave link to a master link.
#[must_use = "the request must be sent or stored"]
pub fn set_master(slave: u32, master: u32) -> Message {
    let mut link = message::link(slave);
    link.attributes.push(LinkAttribute::Controller(master));

    message::request(RouteNetlinkMessage::SetLink(link), message::modify_flags())
}

/// Builds a request that detaches a link from its master.
#[must_use = "the request must be sent or stored"]
pub fn detach(index: u32) -> Message {
    let mut link = message::link(index);
    link.attributes.push(LinkAttribute::Controller(0));

    message::request(RouteNetlinkMessage::SetLink(link), message::modify_flags())
}

/// Builds a request that creates a Linux bridge.
#[must_use = "the request must be sent or stored"]
pub fn create_bridge(name: &Name, stp: bool) -> Message {
    let stp_state = if stp {
        BridgeStpState::KernelStp
    } else {
        BridgeStpState::Disabled
    };

    message::create(
        name,
        None,
        InfoKind::Bridge,
        Some(InfoData::Bridge(vec![InfoBridge::StpState(stp_state)])),
    )
}

/// Builds a request that creates an 802.1Q VLAN stacked on `parent`.
#[must_use = "the request must be sent or stored"]
pub fn create_vlan(name: &Name, parent: u32, id: netmodel::VlanId) -> Message {
    message::create(
        name,
        Some(parent),
        InfoKind::Vlan,
        Some(InfoData::Vlan(vec![InfoVlan::Id(id.get())])),
    )
}

/// Builds a request that creates a Linux bond.
#[must_use = "the request must be sent or stored"]
pub fn create_bond(name: &Name, params: netmodel::bond::Options, primary: Option<u32>) -> Message {
    message::create(
        name,
        None,
        InfoKind::Bond,
        Some(InfoData::Bond(message::bond(&params, primary))),
    )
}

/// Builds a request that creates a dummy link.
#[must_use = "the request must be sent or stored"]
pub fn create_dummy(name: &Name) -> Message {
    message::create(name, None, InfoKind::Dummy, None)
}

/// Builds a request that removes the link at `index`.
#[must_use = "the request must be sent or stored"]
pub fn delete_link(index: u32) -> Message {
    message::request(
        RouteNetlinkMessage::DelLink(message::link(index)),
        message::ack_flags(),
    )
}

/// Builds a dump request for every address.
#[must_use = "the request must be sent or stored"]
pub fn get_addresses() -> Message {
    message::request(
        RouteNetlinkMessage::GetAddress(AddressMessage::default()),
        NLM_F_REQUEST | NLM_F_DUMP,
    )
}

/// Builds a request that adds an address to the link at `index`.
#[must_use = "the request must be sent or stored"]
pub fn add_address(index: u32, address: IpAddr, prefix_len: u8) -> Message {
    let mut message = AddressMessage::default();
    message.header.index = index;
    message.header.prefix_len = prefix_len;

    match address {
        IpAddr::V4(address) => {
            message.header.family = AddressFamily::Inet;
            message::push_ipv4_address(&mut message.attributes, address, prefix_len);
        }
        IpAddr::V6(address) => {
            message.header.family = AddressFamily::Inet6;
            if address.is_multicast() {
                message
                    .attributes
                    .push(AddressAttribute::Multicast(address));
            } else {
                message
                    .attributes
                    .push(AddressAttribute::Address(address.into()));
                message
                    .attributes
                    .push(AddressAttribute::Local(address.into()));
            }
        }
    }

    message::request(
        RouteNetlinkMessage::NewAddress(message),
        message::modify_flags(),
    )
}

/// Builds a request that removes an address from the link at `index`.
#[must_use = "the request must be sent or stored"]
pub fn remove_address(index: u32, address: IpAddr, prefix_len: u8) -> Message {
    let mut message = AddressMessage::default();
    message.header.index = index;
    message.header.prefix_len = prefix_len;
    message.header.family = if address.is_ipv4() {
        AddressFamily::Inet
    } else {
        AddressFamily::Inet6
    };
    message.attributes.push(AddressAttribute::Address(address));
    message.attributes.push(AddressAttribute::Local(address));

    message::request(
        RouteNetlinkMessage::DelAddress(message),
        message::ack_flags(),
    )
}

/// Builds a request that adds a default route through `gateway` on the link at `index`.
#[must_use = "the request must be sent or stored"]
pub fn add_route(index: u32, gateway: IpAddr) -> Message {
    message::request(
        RouteNetlinkMessage::NewRoute(message::route(index, gateway)),
        message::modify_flags(),
    )
}

/// Builds a request that removes the default route through `gateway` on the link at `index`.
#[must_use = "the request must be sent or stored"]
pub fn remove_route(index: u32, gateway: IpAddr) -> Message {
    message::request(
        RouteNetlinkMessage::DelRoute(message::route(index, gateway)),
        message::ack_flags(),
    )
}
