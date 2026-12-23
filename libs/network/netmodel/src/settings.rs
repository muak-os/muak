//! Declarative network configuration types.

use alloc::vec::Vec;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::{Name, VlanConfig, bond};

/// Network configuration covering DNS, IPv6 toggle, and interfaces.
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

/// Bridge-specific configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BridgeConfig {
    /// Member ports attached to the bridge.
    pub port: Vec<Name>,
    /// Whether Spanning Tree Protocol is enabled.
    pub stp: bool,
}

/// IPv4 address provisioning configuration.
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
