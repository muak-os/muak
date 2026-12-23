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

impl InterfaceConfig {
    /// Returns the configured address families enabled by crate features.
    #[must_use = "callers need the exposed address families"]
    pub const fn families(&self) -> Families<'_> {
        Families {
            v4: if cfg!(feature = "ipv4") {
                self.ipv4.as_ref()
            } else {
                None
            },
            v6: if cfg!(feature = "ipv6") {
                self.ipv6.as_ref()
            } else {
                None
            },
        }
    }
}

/// Configured address families exposed for enabled feature flags.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Families<'a> {
    /// Configured IPv4 settings, if IPv4 support is enabled.
    pub v4: Option<&'a Ipv4Config>,
    /// Configured IPv6 settings, if IPv6 support is enabled.
    pub v6: Option<&'a Ipv6Config>,
}

impl Families<'_> {
    /// Returns `true` when neither address family is exposed.
    #[must_use = "callers need to branch on whether any family is exposed"]
    pub const fn is_empty(&self) -> bool {
        self.v4.is_none() && self.v6.is_none()
    }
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
