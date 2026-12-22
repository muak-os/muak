//! Link kind derivation from netlink attributes and interface names.

use netlink_packet_route::link::{InfoKind, LinkAttribute, LinkInfo, LinkMessage};
use netmodel::LinkKind;

pub(crate) fn resolve(message: &LinkMessage, name: &str) -> LinkKind {
    let Some(kind) = from_message(message) else {
        return from_name(name);
    };

    map(kind)
}

fn from_message(message: &LinkMessage) -> Option<&InfoKind> {
    message
        .attributes
        .iter()
        .find_map(|attribute| link_infos(attribute)?.iter().find_map(from_info))
}

const fn link_infos(attribute: &LinkAttribute) -> Option<&[LinkInfo]> {
    let LinkAttribute::LinkInfo(ref infos) = *attribute else {
        return None;
    };

    Some(infos.as_slice())
}

const fn from_info(info: &LinkInfo) -> Option<&InfoKind> {
    let LinkInfo::Kind(ref kind) = *info else {
        return None;
    };

    Some(kind)
}

const fn map(kind: &InfoKind) -> LinkKind {
    match *kind {
        InfoKind::Bond => LinkKind::Bond,
        InfoKind::Bridge => LinkKind::Bridge,
        InfoKind::Dummy => LinkKind::Dummy,
        InfoKind::Vlan => LinkKind::Vlan,
        InfoKind::Tun
        | InfoKind::Vxlan
        | InfoKind::GreTap
        | InfoKind::GreTap6
        | InfoKind::IpIp
        | InfoKind::Ip6Tnl
        | InfoKind::SitTun
        | InfoKind::GreTun
        | InfoKind::GreTun6
        | InfoKind::Vti
        | InfoKind::Geneve
        | InfoKind::Xfrm => LinkKind::Tunnel,
        InfoKind::Ifb
        | InfoKind::Nlmon
        | InfoKind::Veth
        | InfoKind::IpVlan
        | InfoKind::IpVtap
        | InfoKind::MacVlan
        | InfoKind::MacVtap
        | InfoKind::Vrf
        | InfoKind::Gtp
        | InfoKind::Ipoib
        | InfoKind::Wireguard
        | InfoKind::MacSec
        | InfoKind::Hsr
        | InfoKind::Netkit
        | InfoKind::Vxcan
        | InfoKind::Other(_)
        | _ => LinkKind::Virtual,
    }
}

fn from_name(name: &str) -> LinkKind {
    if name == "lo" {
        return LinkKind::Loopback;
    }
    if name.starts_with("wlan") || name.starts_with("wlp") {
        return LinkKind::Wireless;
    }
    if name.starts_with("eth")
        || name.starts_with("enp")
        || name.starts_with("ens")
        || name.starts_with("eno")
        || name.starts_with("end")
    {
        return LinkKind::Ethernet;
    }

    LinkKind::Other
}
