//! No std, safe, sans-io network domain vocabulary with an allocation-free core and configuration types behind the `alloc` feature.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "alloc")]
extern crate alloc;

pub mod bond;
pub mod error;
pub mod ids;
mod interface;
pub mod kinds;
mod link;
mod name;
mod state;
mod vlan;

#[cfg(feature = "alloc")]
use alloc::vec::Vec;
use core::net::IpAddr;
#[cfg(feature = "alloc")]
use core::net::{Ipv4Addr, Ipv6Addr};

use mac::Mac;

const MAX_LEN: usize = 15;

/// Opaque backend link identifier.
///
/// The identifier's value is only meaningful for comparison within one backend or inventory
/// snapshot. It is explicitly not a Linux ifindex.
pub type LinkId = ids::LinkId;

/// Backend-reported link kind.
///
/// Identifies whether a link is Ethernet, loopback, wireless, bridge, VLAN, bond, dummy, tunnel, or
/// another virtual or unknown kind reported by the backend.
pub type LinkKind = kinds::LinkKind;

/// A validated interface label.
///
/// The payload is at most 15 bytes, bounded for compatibility with common Unix interface naming
/// limits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Name {
    bytes: [u8; MAX_LEN],
    len: u8,
}

/// A validated 802.1Q VLAN identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "u16"))]
pub struct VlanId(u16);

/// Administrative state of a network link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AdminState {
    /// Administratively enabled.
    Up,
    /// Administratively disabled.
    #[default]
    Down,
}

/// Carrier state of a network link as reported by the kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CarrierState {
    /// Carrier detected.
    Up,
    /// Carrier down.
    Down,
    /// Carrier dormant, waiting for an external event.
    Dormant,
    /// The driver does not report a carrier state.
    #[default]
    Unknown,
}

/// Address family an address method runs for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// IPv4.
    V4,
    /// IPv6.
    V6,
}

/// Lifecycle phase of an address method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MethodState {
    /// Acquiring address configuration.
    Acquiring,
    /// Configuration is bound and stable.
    Bound,
    /// Running with degraded configuration.
    Degraded,
    /// Method is stopped.
    Stopped,
}

/// Administrative and carrier state of a network link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    /// Link is administratively up and the carrier is usable.
    Up,
    /// Link is administratively up but the carrier is down.
    NoCarrier,
    /// Link is administratively up and the carrier is dormant, waiting for an external event.
    Dormant,
    /// Link is administratively down, so its carrier is not observable. This is not a no-carrier verdict.
    Down,
}

/// A domain snapshot of a network link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Interface label.
    pub name: Name,
    /// Opaque backend link identifier.
    pub id: LinkId,
    /// Hardware address.
    pub mac: Mac,
    /// Maximum transmission unit in bytes.
    pub mtu: u32,
    /// Administrative state.
    pub admin: AdminState,
    /// Carrier state.
    pub carrier: CarrierState,
    /// Backend-reported kind of the link.
    pub kind: LinkKind,
    /// Identifier of the master (bridge/bond) this device is enslaved to, if any.
    pub master: Option<LinkId>,
    /// Bond state the backend reports for this link, when the link is a bond.
    pub bond: Option<bond::State>,
}

/// An IP address with its prefix length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Address {
    /// Assigned IP address.
    pub address: IpAddr,
    /// Prefix length in bits.
    pub prefix_len: u8,
}

/// A route destination with an optional gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    /// Destination IP address.
    pub destination: IpAddr,
    /// Prefix length in bits.
    pub prefix_len: u8,
    /// Optional gateway for the route.
    pub gateway: Option<IpAddr>,
}

/// Network configuration covering DNS, IPv6 toggle, and interfaces.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Config {
    /// Whether IPv6 networking is enabled.
    pub ipv6: bool,
    /// DNS server addresses for name resolution.
    pub dns: Vec<IpAddr>,
    /// Declarative list of network interfaces.
    pub interfaces: Vec<InterfaceConfig>,
}

/// Declarative configuration for a single network interface.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq)]
pub struct InterfaceConfig {
    /// Interface name.
    pub name: Name,
    /// Interface kind.
    pub kind: InterfaceKind,
    /// Optional IPv4 configuration.
    pub ipv4: Option<Ipv4Config>,
    /// Optional IPv6 configuration.
    pub ipv6: Option<Ipv6Config>,
    /// Optional bridge-specific configuration.
    pub bridge: Option<BridgeConfig>,
    /// Optional VLAN-specific configuration.
    pub vlan: Option<VlanConfig>,
    /// Optional bond-specific configuration.
    pub bond: Option<bond::Config>,
}

/// Kind of network interface.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterfaceKind {
    /// Bridge interface connecting multiple networks.
    Bridge,
    /// Standard Ethernet interface.
    Ethernet,
    /// 802.1Q VLAN stacked on another link.
    Vlan,
    /// Aggregated link made of several physical ports.
    Bond,
}

/// Parameters of a link the runtime must ensure exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkSpec {
    /// A virtual link with no physical backing.
    Dummy,
    /// A bridge device.
    Bridge {
        /// Whether Spanning Tree Protocol is enabled.
        stp: bool,
    },
    /// An 802.1Q VLAN stacked on another link.
    Vlan {
        /// Name of the link the VLAN is stacked on.
        parent: Name,
        /// VLAN identifier carried by the link.
        id: VlanId,
    },
    /// An aggregated link made of several physical ports.
    Bond {
        /// Parameters of the aggregated link.
        options: bond::Options,
    },
}

#[cfg(feature = "alloc")]
impl From<&BridgeConfig> for LinkSpec {
    fn from(config: &BridgeConfig) -> Self {
        Self::Bridge { stp: config.stp }
    }
}

impl From<&VlanConfig> for LinkSpec {
    fn from(config: &VlanConfig) -> Self {
        Self::Vlan {
            parent: config.parent,
            id: config.id,
        }
    }
}

/// Bridge-specific configuration.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BridgeConfig {
    /// Member ports attached to the bridge.
    pub port: Vec<Name>,
    /// Whether Spanning Tree Protocol is enabled.
    pub stp: bool,
}

/// VLAN-specific configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VlanConfig {
    /// Name of the link the VLAN is stacked on.
    pub parent: Name,
    /// VLAN identifier carried by the link.
    pub id: VlanId,
}

/// IPv4 address provisioning configuration.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ipv4Config {
    /// Address and prefix length pairs.
    pub addresses: Vec<(Ipv4Addr, u8)>,
    /// Optional default gateway.
    pub gateway: Option<Ipv4Addr>,
    /// DNS server addresses.
    pub dns: Vec<Ipv4Addr>,
    /// Whether the interface acquires its address over `DHCPv4`.
    pub dhcp: bool,
}

/// IPv6 address provisioning configuration.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ipv6Config {
    /// Address and prefix length pairs.
    pub addresses: Vec<(Ipv6Addr, u8)>,
    /// Optional default gateway.
    pub gateway: Option<Ipv6Addr>,
    /// DNS server addresses.
    pub dns: Vec<Ipv6Addr>,
    /// Whether stateless autoconfiguration is enabled.
    pub autoconf: bool,
}

/// A link lifecycle event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkEvent {
    /// Carrier detected on the link.
    Up {
        /// Interface label.
        name: Name,
        /// Opaque backend link identifier.
        id: LinkId,
    },
    /// Carrier lost on the link.
    Down {
        /// Interface label.
        name: Name,
        /// Opaque backend link identifier.
        id: LinkId,
    },
    /// The link was added.
    Added {
        /// Interface label.
        name: Name,
        /// Opaque backend link identifier.
        id: LinkId,
        /// Hardware address.
        mac: Mac,
    },
    /// The link was removed.
    Deleted {
        /// Interface label.
        name: Name,
        /// Opaque backend link identifier.
        id: LinkId,
    },
}
