//! Network interfaces, DNS, and IPv6 configuration.

mod validate;

use alloc::fmt;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use core::str::FromStr;

use serde::{Deserialize, Serialize};

/// Network configuration covering DNS, IPv6 toggle, and interfaces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Whether IPv6 networking is enabled.
    pub ipv6: bool,
    /// DNS server addresses for name resolution.
    pub dns: Vec<IpAddr>,
    /// Declarative list of network interfaces.
    pub interfaces: Vec<InterfaceConfig>,
}

impl Config {
    /// Returns an iterator over the IPv4 DNS addresses.
    pub fn ipv4_dns(&self) -> impl Iterator<Item = Ipv4Addr> + '_ {
        self.dns.iter().filter_map(|addr| match *addr {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        })
    }

    /// Returns an iterator over the IPv6 DNS addresses.
    pub fn ipv6_dns(&self) -> impl Iterator<Item = Ipv6Addr> + '_ {
        self.dns.iter().filter_map(|addr| match *addr {
            IpAddr::V6(v6) => Some(v6),
            IpAddr::V4(_) => None,
        })
    }

    /// Validates that interface names are unique, that each interface matches its type, that a
    /// bridge lists at most one port, that no VLAN is stacked on a parent cycle, that no bridge or
    /// bond enslaves a VLAN stacked on itself, that bond slaves obey the aggregation rules, and
    /// that every declared Ethernet is a bond port or the only Ethernet uplink.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::ConfigError::ValidationError`] when two interfaces share a name, when
    /// an interface carries a block that does not match its type or lacks the block its type needs,
    /// when a bridge lists more than one port, when a VLAN is its own parent, when VLAN parents
    /// form a cycle, when a bridge or bond enslaves a VLAN whose parent is that same master, when
    /// a bond breaks a slave or mode rule, or when a declared Ethernet is not a bond port or a
    /// second Ethernet is declared without a bond.
    pub fn validate(&self) -> crate::error::Result<()> {
        validate::interfaces(self)
    }
}

/// Declarative configuration for a single network interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterfaceConfig {
    /// Interface name (e.g. `eth0`, `br0`).
    pub name: netmodel::Name,
    /// Interface type: `bridge`, `ethernet`, `bond` or `vlan`.
    #[serde(rename = "type")]
    pub kind: InterfaceKind,
    /// Optional IPv4 configuration.
    #[serde(default)]
    pub ipv4: Option<Ipv4InterfaceConfig>,
    /// Optional IPv6 configuration.
    #[serde(default)]
    pub ipv6: Option<Ipv6InterfaceConfig>,
    /// Optional bridge-specific configuration.
    #[serde(default)]
    pub bridge: Option<BridgeConfig>,
    /// Optional VLAN-specific configuration.
    #[serde(default)]
    pub vlan: Option<VlanConfig>,
    /// Optional bond-specific configuration.
    #[serde(default)]
    pub bond: Option<BondConfig>,
}

/// The type of network interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InterfaceKind {
    /// Bridge interface connecting multiple networks.
    Bridge,
    /// Standard Ethernet interface.
    Ethernet,
    /// 802.1Q VLAN stacked on another link.
    Vlan,
    /// Aggregated link bonding several ports into one.
    Bond,
}

/// An IPv4 address with a CIDR prefix length, serialized as `"a.b.c.d/prefix"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr4 {
    /// IPv4 address component.
    pub address: Ipv4Addr,
    /// CIDR prefix length (0–32).
    pub prefix: u8,
}

impl FromStr for Cidr4 {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (addr_part, prefix_part) = s
            .split_once('/')
            .ok_or_else(|| format!("missing '/' in CIDR address: '{s}'"))?;
        let address = addr_part
            .parse::<Ipv4Addr>()
            .map_err(|e| format!("invalid IPv4 address '{addr_part}': {e}"))?;
        let prefix = prefix_part
            .parse::<u8>()
            .map_err(|e| format!("invalid prefix length '{prefix_part}': {e}"))?;
        if prefix > 32 {
            return Err(format!("prefix length {prefix} exceeds 32"));
        }

        Ok(Self { address, prefix })
    }
}

impl fmt::Display for Cidr4 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.address, self.prefix)
    }
}

impl Serialize for Cidr4 {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Cidr4 {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;

        text.parse::<Cidr4>().map_err(serde::de::Error::custom)
    }
}

/// An IPv6 address with a CIDR prefix length, serialized as `"addr/prefix"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr6 {
    /// IPv6 address component.
    pub address: Ipv6Addr,
    /// CIDR prefix length (0–128).
    pub prefix: u8,
}

impl FromStr for Cidr6 {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (addr_part, prefix_part) = s
            .split_once('/')
            .ok_or_else(|| format!("missing '/' in CIDR address: '{s}'"))?;
        let address = addr_part
            .parse::<Ipv6Addr>()
            .map_err(|e| format!("invalid IPv6 address '{addr_part}': {e}"))?;
        let prefix = prefix_part
            .parse::<u8>()
            .map_err(|e| format!("invalid prefix length '{prefix_part}': {e}"))?;
        if prefix > 128 {
            return Err(format!("prefix length {prefix} exceeds 128"));
        }

        Ok(Self { address, prefix })
    }
}

impl fmt::Display for Cidr6 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.address, self.prefix)
    }
}

impl Serialize for Cidr6 {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Cidr6 {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;

        text.parse::<Cidr6>().map_err(serde::de::Error::custom)
    }
}

/// IPv4 configuration for a network interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Ipv4InterfaceConfig {
    /// Whether to use DHCP for IPv4 address assignment.
    pub dhcp: bool,
    /// Static IPv4 addresses with CIDR notation.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<Cidr4>,
    /// Optional IPv4 gateway address.
    pub gateway: Option<Ipv4Addr>,
}

/// IPv6 configuration for a network interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Ipv6InterfaceConfig {
    /// Whether to use SLAAC for IPv6 address assignment.
    pub autoconf: bool,
    /// Static IPv6 addresses with CIDR notation.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<Cidr6>,
    /// Optional IPv6 gateway address.
    pub gateway: Option<Ipv6Addr>,
}

/// Bridge-specific configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct BridgeConfig {
    /// Member ports attached to the bridge.
    pub port: Vec<netmodel::Name>,
    /// Whether Spanning Tree Protocol is enabled.
    pub stp: bool,
}

/// Bond-specific configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BondConfig {
    /// Member ports aggregated by the bond.
    #[serde(default)]
    pub port: Vec<netmodel::Name>,
    /// Aggregation mode. Required so a config cannot silently inherit the kernel `balance-rr`.
    pub mode: netmodel::bond::Mode,
    /// Link monitoring interval in milliseconds.
    #[serde(default = "default_miimon")]
    pub miimon: u32,
    /// Delay before a port is considered up, in milliseconds. The kernel requires a multiple of
    /// `miimon` and the builder rounds down.
    #[serde(default)]
    pub updelay: u32,
    /// Delay before a port is considered down, in milliseconds. The kernel requires a multiple of
    /// `miimon` and the builder rounds down.
    #[serde(default)]
    pub downdelay: u32,
    /// Policy for the MAC address the bond presents.
    #[serde(default)]
    pub fail_over_mac: netmodel::bond::FailOverMac,
    /// Port that must be active whenever it is available.
    #[serde(default)]
    pub primary: Option<netmodel::Name>,
    /// Policy for when the primary port wins back the active role.
    #[serde(default)]
    pub primary_reselect: netmodel::bond::PrimaryReselect,
}

/// VLAN-specific configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VlanConfig {
    /// Link the VLAN is stacked on. `auto` follows the uplink; naming a bridge stacks the VLAN on
    /// that bridge.
    pub parent: netmodel::Name,
    /// VLAN identifier carried by the link.
    pub id: netmodel::VlanId,
}

const fn default_miimon() -> u32 {
    100
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{Codec as _, TomlCodec};

    fn vlan_interface_toml(id: &str) -> String {
        let body =
            "[[network.interfaces]]\nname = \"br0.100\"\ntype = \"vlan\"\nvlan.parent = \"br0\"\n";

        alloc::format!("api_version = \"muak.dev/config/v1-beta\"\n{body}vlan.id = {id}\n")
    }

    #[test]
    fn cidr4_parse_valid() {
        // ARRANGE / ACT
        let cidr: Cidr4 = "192.168.1.10/24".parse().unwrap();

        // ASSERT
        assert_eq!(cidr.address, "192.168.1.10".parse::<Ipv4Addr>().unwrap());
        assert_eq!(cidr.prefix, 24);
    }

    #[test]
    fn cidr4_parse_prefix_zero() {
        let cidr: Cidr4 = "0.0.0.0/0".parse().unwrap();
        assert_eq!(cidr.prefix, 0);
    }

    #[test]
    fn cidr4_parse_prefix_32() {
        let cidr: Cidr4 = "10.0.0.1/32".parse().unwrap();
        assert_eq!(cidr.prefix, 32);
    }

    #[test]
    fn cidr4_parse_rejects_missing_slash() {
        "192.168.1.1".parse::<Cidr4>().unwrap_err();
    }

    #[test]
    fn cidr4_parse_rejects_invalid_ip() {
        "999.0.0.1/24".parse::<Cidr4>().unwrap_err();
    }

    #[test]
    fn cidr4_parse_rejects_prefix_over_32() {
        "192.168.1.1/33".parse::<Cidr4>().unwrap_err();
    }

    #[test]
    fn cidr4_display_round_trip() {
        // ARRANGE
        let input = "10.0.0.5/16";

        // ACT
        let cidr: Cidr4 = input.parse().unwrap();

        // ASSERT
        assert_eq!(cidr.to_string(), input);
    }

    #[test]
    fn cidr4_serde_round_trip() {
        // ARRANGE
        #[derive(Serialize, Deserialize)]
        struct Wrapper {
            cidr: Cidr4,
        }
        let wrapper = Wrapper {
            cidr: Cidr4 {
                address: "192.168.0.1".parse().unwrap(),
                prefix: 24,
            },
        };

        // ACT
        let serialized = toml::to_string(&wrapper).unwrap();
        let deserialized: Wrapper = toml::from_str(&serialized).unwrap();

        // ASSERT
        assert_eq!(wrapper.cidr, deserialized.cidr);
    }

    #[test]
    fn network_config_dns_valid_populates_split_lists() {
        // ARRANGE
        let toml_str = r#"
api_version = "muak.dev/config/v1-beta"

[network]
dns = ["9.9.9.9", "2620:fe::fe"]
"#;

        // ACT
        let config: crate::system::Config = TomlCodec::decode(toml_str).unwrap();
        let v4: Vec<Ipv4Addr> = config.network.ipv4_dns().collect();
        let v6: Vec<Ipv6Addr> = config.network.ipv6_dns().collect();

        // ASSERT
        assert_eq!(v4.len(), 1);
        assert_eq!(v6.len(), 1);
        assert_eq!(v4.first(), Some(&"9.9.9.9".parse::<Ipv4Addr>().unwrap()));
    }

    #[test]
    fn network_config_dns_invalid_rejects_at_deserialization() {
        // ARRANGE
        let toml_str = r#"
api_version = "muak.dev/config/v1-beta"

[network]
dns = ["not-an-ip"]
"#;

        // ACT & ASSERT
        TomlCodec::decode::<crate::system::Config>(toml_str).unwrap_err();
    }

    #[test]
    fn multiple_addresses_deserialization() {
        // ARRANGE
        let toml_str = r#"
api_version = "muak.dev/config/v1-beta"

[[network.interfaces]]
name = "eth0"
type = "ethernet"
ipv4.addresses = ["192.168.1.10/24", "10.0.0.1/8"]
ipv4.gateway = "192.168.1.1"
"#;

        // ACT
        let config: crate::system::Config = TomlCodec::decode(toml_str).unwrap();
        let iface = config.network.interfaces.first().unwrap();
        let ipv4 = iface.ipv4.as_ref().unwrap();

        // ASSERT
        assert_eq!(ipv4.addresses.len(), 2);
        assert_eq!(
            ipv4.addresses.first().map(Cidr4::to_string).as_deref(),
            Some("192.168.1.10/24")
        );
        assert_eq!(
            ipv4.addresses.get(1).map(Cidr4::to_string).as_deref(),
            Some("10.0.0.1/8")
        );
        assert_eq!(
            ipv4.gateway,
            Some("192.168.1.1".parse::<Ipv4Addr>().unwrap())
        );
    }

    #[test]
    fn vlan_interface_decodes_with_parent_and_id() {
        // ARRANGE
        let toml_str = r#"
api_version = "muak.dev/config/v1-beta"

[[network.interfaces]]
name = "br0.100"
type = "vlan"
vlan.parent = "br0"
vlan.id = 100
"#;

        // ACT
        let config: crate::system::Config = TomlCodec::decode(toml_str).unwrap();
        let iface = config.network.interfaces.first().unwrap();

        // ASSERT
        assert_eq!(iface.kind, InterfaceKind::Vlan);
        let vlan = iface.vlan.as_ref().unwrap();
        assert_eq!(vlan.parent, "br0");
        assert_eq!(vlan.id.get(), 100);
    }

    #[test]
    fn vlan_id_zero_is_rejected_at_decode() {
        // ARRANGE
        let toml_str = vlan_interface_toml("0");

        // ACT
        let error = TomlCodec::decode::<crate::system::Config>(&toml_str).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("outside 1..=4094"), "{error}");
    }

    #[test]
    fn vlan_id_reserved_upper_value_is_rejected_at_decode() {
        // ARRANGE
        let toml_str = vlan_interface_toml("4095");

        // ACT
        let error = TomlCodec::decode::<crate::system::Config>(&toml_str).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("outside 1..=4094"), "{error}");
    }

    #[test]
    fn dhcp_interface_has_empty_addresses_by_default() {
        // ARRANGE
        let toml_str = r#"
api_version = "muak.dev/config/v1-beta"

[[network.interfaces]]
name = "eth0"
type = "ethernet"
ipv4.dhcp = true
"#;

        // ACT
        let config: crate::system::Config = TomlCodec::decode(toml_str).unwrap();
        let ipv4 = config
            .network
            .interfaces
            .first()
            .and_then(|iface| iface.ipv4.as_ref())
            .unwrap();

        // ASSERT
        assert!(ipv4.dhcp);
        assert_eq!(ipv4.addresses, Vec::<Cidr4>::new());
        assert!(ipv4.gateway.is_none());
    }

    #[test]
    fn cidr6_parse_valid() {
        // ARRANGE / ACT
        let cidr: Cidr6 = "2001:db8::1/64".parse().unwrap();

        // ASSERT
        assert_eq!(cidr.address, "2001:db8::1".parse::<Ipv6Addr>().unwrap());
        assert_eq!(cidr.prefix, 64);
    }

    #[test]
    fn cidr6_parse_prefix_zero() {
        let cidr: Cidr6 = "::/0".parse().unwrap();
        assert_eq!(cidr.prefix, 0);
    }

    #[test]
    fn cidr6_parse_prefix_128() {
        let cidr: Cidr6 = "::1/128".parse().unwrap();
        assert_eq!(cidr.prefix, 128);
    }

    #[test]
    fn cidr6_parse_rejects_missing_slash() {
        "2001:db8::1".parse::<Cidr6>().unwrap_err();
    }

    #[test]
    fn cidr6_parse_rejects_invalid_ip() {
        "gggg::1/64".parse::<Cidr6>().unwrap_err();
    }

    #[test]
    fn cidr6_parse_rejects_prefix_over_128() {
        "::1/129".parse::<Cidr6>().unwrap_err();
    }

    #[test]
    fn cidr6_display_round_trip() {
        // ARRANGE
        let input = "2001:db8::1/64";

        // ACT
        let cidr: Cidr6 = input.parse().unwrap();

        // ASSERT
        assert_eq!(cidr.to_string(), input);
    }

    #[test]
    fn cidr6_serde_round_trip() {
        // ARRANGE
        #[derive(Serialize, Deserialize)]
        struct Wrapper {
            cidr: Cidr6,
        }
        let wrapper = Wrapper {
            cidr: Cidr6 {
                address: "2001:db8::1".parse().unwrap(),
                prefix: 64,
            },
        };

        // ACT
        let serialized = toml::to_string(&wrapper).unwrap();
        let deserialized: Wrapper = toml::from_str(&serialized).unwrap();

        // ASSERT
        assert_eq!(wrapper.cidr, deserialized.cidr);
    }

    #[test]
    fn static_ipv6_interface_deserialization() {
        // ARRANGE
        let toml_str = r#"
api_version = "muak.dev/config/v1-beta"

[[network.interfaces]]
name = "eth0"
type = "ethernet"
ipv6.addresses = ["2001:db8::1/64", "2001:db8::2/64"]
ipv6.gateway = "2001:db8::1"
"#;

        // ACT
        let config: crate::system::Config = TomlCodec::decode(toml_str).unwrap();
        let iface = config.network.interfaces.first().unwrap();
        let ipv6 = iface.ipv6.as_ref().unwrap();

        // ASSERT
        assert_eq!(ipv6.addresses.len(), 2);
        assert_eq!(
            ipv6.addresses.first().map(Cidr6::to_string).as_deref(),
            Some("2001:db8::1/64")
        );
        assert_eq!(
            ipv6.addresses.get(1).map(Cidr6::to_string).as_deref(),
            Some("2001:db8::2/64")
        );
        assert_eq!(
            ipv6.gateway,
            Some("2001:db8::1".parse::<Ipv6Addr>().unwrap())
        );
        assert!(!ipv6.autoconf);
    }

    #[test]
    fn auto_ethernet_interface_deserialization() {
        // ARRANGE
        let toml_str = r#"
api_version = "muak.dev/config/v1-beta"

[[network.interfaces]]
name = "auto"
type = "ethernet"
ipv4.dhcp = true
ipv6.autoconf = true
"#;

        // ACT
        let config: crate::system::Config = TomlCodec::decode(toml_str).unwrap();
        let iface = config.network.interfaces.first().unwrap();

        // ASSERT
        assert_eq!(iface.name, "auto");
        assert_eq!(iface.kind, InterfaceKind::Ethernet);
        assert!(iface.ipv4.as_ref().unwrap().dhcp);
        assert!(iface.ipv6.as_ref().unwrap().autoconf);
    }

    #[test]
    fn interface_name_longer_than_fifteen_bytes_is_rejected() {
        // ARRANGE
        let toml_str = r#"
api_version = "muak.dev/config/v1-beta"

[[network.interfaces]]
name = "a-name-longer-than-fifteen-bytes"
type = "ethernet"
"#;

        // ACT
        let error = TomlCodec::decode::<crate::system::Config>(toml_str).unwrap_err();

        // ASSERT
        let message = error.to_string();
        assert!(message.contains("invalid interface name"));
        assert!(message.contains("a-name-longer-than-fifteen-bytes"));
    }

    #[test]
    fn interface_name_with_a_nul_byte_is_rejected() {
        // ARRANGE
        let toml_str = r#"
api_version = "muak.dev/config/v1-beta"

[[network.interfaces]]
name = "eth\u0000"
type = "ethernet"
"#;

        // ACT
        let error = TomlCodec::decode::<crate::system::Config>(toml_str).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("contains a NUL byte"));
    }

    #[test]
    fn interface_names_and_bridge_ports_round_trip_as_plain_strings() {
        // ARRANGE
        let toml_str = r#"
api_version = "muak.dev/config/v1-beta"

[[network.interfaces]]
name = "auto"
type = "ethernet"

[[network.interfaces]]
name = "br0"
type = "bridge"
bridge.port = ["eth0", "eth1"]
"#;

        // ACT
        let decoded: crate::system::Config = TomlCodec::decode(toml_str).unwrap();
        let encoded = TomlCodec::encode(&decoded).unwrap();
        let document: toml::Value = toml::from_str(&encoded).unwrap();
        let round_tripped: crate::system::Config = TomlCodec::decode(&encoded).unwrap();

        // ASSERT
        let interfaces = document
            .get("network")
            .and_then(|network| network.get("interfaces"))
            .and_then(toml::Value::as_array)
            .expect("interfaces array");
        assert_eq!(
            interfaces[0].get("name").and_then(toml::Value::as_str),
            Some("auto")
        );
        let ports: Vec<&str> = interfaces[1]
            .get("bridge")
            .and_then(|bridge| bridge.get("port"))
            .and_then(toml::Value::as_array)
            .expect("port array")
            .iter()
            .filter_map(toml::Value::as_str)
            .collect();
        assert_eq!(ports, ["eth0", "eth1"]);
        assert_eq!(round_tripped.network, decoded.network);
    }
}
