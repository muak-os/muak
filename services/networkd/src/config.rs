//! Conversion from the system network configuration to the network model configuration.

use core::net::{Ipv4Addr, Ipv6Addr};

use config::system::network;

struct Dns {
    v4: Vec<Ipv4Addr>,
    v6: Vec<Ipv6Addr>,
}

/// Converts the system network configuration into a network model configuration.
#[must_use = "the caller needs the network configuration to build the loop"]
pub fn convert(config: &network::Config) -> netmodel::Config {
    let dns = Dns {
        v4: config.ipv4_dns().collect(),
        v6: config.ipv6_dns().collect(),
    };

    netmodel::Config {
        ipv6: config.ipv6,
        dns: config.dns.clone(),
        interfaces: config
            .interfaces
            .iter()
            .map(|interface| interface_config(&dns, config.ipv6, interface))
            .collect(),
    }
}

fn interface_config(
    dns: &Dns,
    ipv6_enabled: bool,
    source: &network::InterfaceConfig,
) -> netmodel::InterfaceConfig {
    netmodel::InterfaceConfig {
        name: source.name,
        kind: kind(&source.kind),
        ipv4: source
            .ipv4
            .as_ref()
            .and_then(|ipv4| ipv4_config(&dns.v4, ipv4)),
        ipv6: source
            .ipv6
            .as_ref()
            .and_then(|ipv6| ipv6_config(ipv6_enabled, &dns.v6, ipv6)),
        bridge: source.bridge.as_ref().map(bridge_config),
        vlan: source.vlan.as_ref().map(vlan_config),
        bond: source.bond.as_ref().map(bond_config),
    }
}

const fn kind(kind: &network::InterfaceKind) -> netmodel::InterfaceKind {
    match *kind {
        network::InterfaceKind::Bridge => netmodel::InterfaceKind::Bridge,
        network::InterfaceKind::Ethernet => netmodel::InterfaceKind::Ethernet,
        network::InterfaceKind::Vlan => netmodel::InterfaceKind::Vlan,
        network::InterfaceKind::Bond => netmodel::InterfaceKind::Bond,
    }
}

fn bridge_config(config: &network::BridgeConfig) -> netmodel::BridgeConfig {
    netmodel::BridgeConfig {
        port: Vec::from_iter(config.port.iter().copied()),
        stp: config.stp,
    }
}

const fn vlan_config(config: &network::VlanConfig) -> netmodel::VlanConfig {
    netmodel::VlanConfig {
        parent: config.parent,
        id: config.id,
    }
}

fn bond_config(config: &network::BondConfig) -> netmodel::bond::Config {
    netmodel::bond::Config {
        port: Vec::from_iter(config.port.iter().copied()),
        mode: config.mode,
        miimon: config.miimon,
        updelay: config.updelay,
        downdelay: config.downdelay,
        fail_over_mac: config.fail_over_mac,
        primary: config.primary,
        primary_reselect: config.primary_reselect,
    }
}

#[cfg(feature = "ipv4")]
fn ipv4_config(
    dns: &[Ipv4Addr],
    source: &network::Ipv4InterfaceConfig,
) -> Option<netmodel::Ipv4Config> {
    if source.dhcp {
        return Some(netmodel::Ipv4Config {
            addresses: Vec::new(),
            gateway: None,
            dns: dns.to_vec(),
            dhcp: true,
        });
    }
    if source.addresses.is_empty() {
        return None;
    }

    Some(netmodel::Ipv4Config {
        addresses: source
            .addresses
            .iter()
            .map(|cidr| (cidr.address, cidr.prefix))
            .collect(),
        gateway: source.gateway,
        dns: dns.to_vec(),
        dhcp: false,
    })
}

#[cfg(not(feature = "ipv4"))]
fn ipv4_config(
    _dns: &[Ipv4Addr],
    _source: &network::Ipv4InterfaceConfig,
) -> Option<netmodel::Ipv4Config> {
    None
}

#[cfg(feature = "ipv6")]
fn ipv6_config(
    ipv6_enabled: bool,
    dns: &[Ipv6Addr],
    source: &network::Ipv6InterfaceConfig,
) -> Option<netmodel::Ipv6Config> {
    if !source.addresses.is_empty() {
        return Some(netmodel::Ipv6Config {
            addresses: source
                .addresses
                .iter()
                .map(|cidr| (cidr.address, cidr.prefix))
                .collect(),
            gateway: source.gateway,
            dns: dns.to_vec(),
            autoconf: false,
        });
    }
    if source.autoconf && ipv6_enabled {
        return Some(netmodel::Ipv6Config {
            addresses: Vec::new(),
            gateway: None,
            dns: dns.to_vec(),
            autoconf: true,
        });
    }

    None
}

#[cfg(not(feature = "ipv6"))]
fn ipv6_config(
    _ipv6_enabled: bool,
    _dns: &[Ipv6Addr],
    _source: &network::Ipv6InterfaceConfig,
) -> Option<netmodel::Ipv6Config> {
    None
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "ipv6")]
    use core::net::Ipv6Addr;
    use core::net::{IpAddr, Ipv4Addr};

    use super::*;

    fn interface(name: &str, kind: network::InterfaceKind) -> network::InterfaceConfig {
        network::InterfaceConfig {
            name: netmodel::Name::new(name).expect("valid name"),
            kind,
            ipv4: None,
            ipv6: None,
            bridge: None,
            vlan: None,
            bond: None,
        }
    }

    fn mixed_dns() -> Vec<IpAddr> {
        vec![
            IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
            IpAddr::V6("2001:4860:4860::8888".parse().expect("valid address")),
        ]
    }

    #[test]
    fn convert_empty_config_has_no_interfaces() {
        // ARRANGE
        let source = network::Config::default();

        // ACT
        let config = convert(&source);

        // ASSERT
        assert!(!config.ipv6);
        assert_eq!(config.dns, Vec::<IpAddr>::new());
        assert_eq!(config.interfaces, Vec::<netmodel::InterfaceConfig>::new());
    }

    #[test]
    fn convert_copies_dns_and_ipv6_toggle() {
        // ARRANGE
        let source = network::Config {
            ipv6: true,
            dns: mixed_dns(),
            interfaces: Vec::new(),
        };

        // ACT
        let config = convert(&source);

        // ASSERT
        assert!(config.ipv6);
        assert_eq!(config.dns, mixed_dns());
    }

    #[test]
    fn convert_maps_ethernet_kind() {
        // ARRANGE
        let source = network::Config {
            ipv6: false,
            dns: Vec::new(),
            interfaces: vec![interface("eth0", network::InterfaceKind::Ethernet)],
        };

        // ACT
        let config = convert(&source);

        // ASSERT
        assert_eq!(config.interfaces[0].kind, netmodel::InterfaceKind::Ethernet);
    }

    #[test]
    fn convert_maps_bridge_config() {
        // ARRANGE
        let mut iface = interface("br0", network::InterfaceKind::Bridge);
        iface.bridge = Some(network::BridgeConfig {
            port: vec![
                netmodel::Name::new("eth0").expect("valid name"),
                netmodel::Name::new("eth1").expect("valid name"),
            ],
            stp: true,
        });
        let source = network::Config {
            ipv6: false,
            dns: Vec::new(),
            interfaces: vec![iface],
        };

        // ACT
        let config = convert(&source);

        // ASSERT
        assert_eq!(config.interfaces[0].kind, netmodel::InterfaceKind::Bridge);
        let bridge = config.interfaces[0].bridge.as_ref().expect("bridge config");
        assert_eq!(
            bridge.port,
            vec![
                netmodel::Name::new("eth0").expect("valid name"),
                netmodel::Name::new("eth1").expect("valid name"),
            ]
        );
        assert!(bridge.stp);
    }

    #[test]
    fn convert_maps_vlan_config() {
        // ARRANGE
        let mut iface = interface("br0.100", network::InterfaceKind::Vlan);
        iface.vlan = Some(network::VlanConfig {
            parent: netmodel::Name::new("br0").expect("valid name"),
            id: netmodel::VlanId::try_from(100).expect("valid vlan id"),
        });
        let source = network::Config {
            ipv6: false,
            dns: Vec::new(),
            interfaces: vec![iface],
        };

        // ACT
        let config = convert(&source);

        // ASSERT
        assert_eq!(config.interfaces[0].kind, netmodel::InterfaceKind::Vlan);
        let vlan = config.interfaces[0].vlan.expect("vlan config");
        assert_eq!(vlan.parent, netmodel::Name::new("br0").expect("valid name"));
        assert_eq!(
            vlan.id,
            netmodel::VlanId::try_from(100).expect("valid vlan id")
        );
    }

    #[test]
    fn convert_vlan_without_a_vlan_block_is_none() {
        // ARRANGE
        let source = network::Config {
            ipv6: false,
            dns: Vec::new(),
            interfaces: vec![interface("br0.100", network::InterfaceKind::Vlan)],
        };

        // ACT
        let config = convert(&source);

        // ASSERT
        assert!(config.interfaces[0].vlan.is_none());
    }

    #[test]
    fn convert_maps_bond_config() {
        // ARRANGE
        let mut iface = interface("bond0", network::InterfaceKind::Bond);
        iface.bond = Some(network::BondConfig {
            port: vec![
                netmodel::Name::new("eno1").expect("valid name"),
                netmodel::Name::new("eno2").expect("valid name"),
            ],
            mode: netmodel::bond::Mode::Lacp,
            miimon: 250,
            updelay: 500,
            downdelay: 750,
            fail_over_mac: netmodel::bond::FailOverMac::Follow,
            primary: Some(netmodel::Name::new("eno2").expect("valid name")),
            primary_reselect: netmodel::bond::PrimaryReselect::Failure,
        });
        let source = network::Config {
            ipv6: false,
            dns: Vec::new(),
            interfaces: vec![iface],
        };

        // ACT
        let config = convert(&source);

        // ASSERT
        assert_eq!(config.interfaces[0].kind, netmodel::InterfaceKind::Bond);
        let bond = config.interfaces[0].bond.as_ref().expect("bond config");
        assert_eq!(
            bond.port,
            vec![
                netmodel::Name::new("eno1").expect("valid name"),
                netmodel::Name::new("eno2").expect("valid name"),
            ]
        );
        assert_eq!(bond.mode, netmodel::bond::Mode::Lacp);
        assert_eq!(bond.miimon, 250);
        assert_eq!(bond.updelay, 500);
        assert_eq!(bond.downdelay, 750);
        assert_eq!(bond.fail_over_mac, netmodel::bond::FailOverMac::Follow);
        assert_eq!(
            bond.primary,
            Some(netmodel::Name::new("eno2").expect("valid name"))
        );
        assert_eq!(
            bond.primary_reselect,
            netmodel::bond::PrimaryReselect::Failure
        );
    }

    #[test]
    fn convert_bond_defaults_match_netmodel_defaults() {
        // ARRANGE
        let document = concat!(
            "api_version = \"muak.dev/config/v1-beta\"\n",
            "\n[host]\nname = \"muak\"\nport = 50051\nntp = \"pool.ntp.org\"\n",
            "\n[[network.interfaces]]\nname = \"bond0\"\ntype = \"bond\"\n",
            "bond.port = [\"eno1\", \"eno2\"]\nbond.mode = \"active-backup\"\n",
        );
        let source = config::system::parse_from_str(document)
            .expect("valid config")
            .network;

        // ACT
        let config = convert(&source);

        // ASSERT
        let expected = netmodel::bond::Config {
            port: vec![
                netmodel::Name::new("eno1").expect("valid name"),
                netmodel::Name::new("eno2").expect("valid name"),
            ],
            mode: netmodel::bond::Mode::ActiveBackup,
            ..netmodel::bond::Config::default()
        };
        assert_eq!(config.interfaces[0].bond.as_ref(), Some(&expected));
    }

    #[test]
    fn convert_bond_without_a_bond_block_is_none() {
        // ARRANGE
        let source = network::Config {
            ipv6: false,
            dns: Vec::new(),
            interfaces: vec![interface("bond0", network::InterfaceKind::Bond)],
        };

        // ACT
        let config = convert(&source);

        // ASSERT
        assert!(config.interfaces[0].bond.is_none());
    }

    #[cfg(feature = "ipv4")]
    #[test]
    fn convert_ipv4_dhcp_uses_config_dns() {
        // ARRANGE
        let mut iface = interface("eth0", network::InterfaceKind::Ethernet);
        iface.ipv4 = Some(network::Ipv4InterfaceConfig {
            dhcp: true,
            addresses: Vec::new(),
            gateway: Some(Ipv4Addr::new(192, 168, 1, 1)),
        });
        let source = network::Config {
            ipv6: false,
            dns: mixed_dns(),
            interfaces: vec![iface],
        };

        // ACT
        let config = convert(&source);

        // ASSERT
        let ipv4 = config.interfaces[0].ipv4.as_ref().expect("ipv4 config");
        assert!(ipv4.dhcp);
        assert_eq!(ipv4.addresses, Vec::<(Ipv4Addr, u8)>::new());
        assert_eq!(ipv4.gateway, None);
        assert_eq!(ipv4.dns, vec![Ipv4Addr::new(8, 8, 8, 8)]);
    }

    #[cfg(feature = "ipv4")]
    #[test]
    fn convert_ipv4_static_addresses_and_gateway() {
        // ARRANGE
        let mut iface = interface("eth0", network::InterfaceKind::Ethernet);
        iface.ipv4 = Some(network::Ipv4InterfaceConfig {
            dhcp: false,
            addresses: vec![network::Cidr4 {
                address: Ipv4Addr::new(10, 0, 0, 2),
                prefix: 24,
            }],
            gateway: Some(Ipv4Addr::new(10, 0, 0, 1)),
        });
        let source = network::Config {
            ipv6: false,
            dns: mixed_dns(),
            interfaces: vec![iface],
        };

        // ACT
        let config = convert(&source);

        // ASSERT
        let ipv4 = config.interfaces[0].ipv4.as_ref().expect("ipv4 config");
        assert!(!ipv4.dhcp);
        assert_eq!(ipv4.addresses, vec![(Ipv4Addr::new(10, 0, 0, 2), 24)]);
        assert_eq!(ipv4.gateway, Some(Ipv4Addr::new(10, 0, 0, 1)));
        assert_eq!(ipv4.dns, vec![Ipv4Addr::new(8, 8, 8, 8)]);
    }

    #[cfg(feature = "ipv4")]
    #[test]
    fn convert_ipv4_without_dhcp_or_addresses_is_none() {
        // ARRANGE
        let mut iface = interface("eth0", network::InterfaceKind::Ethernet);
        iface.ipv4 = Some(network::Ipv4InterfaceConfig::default());
        let source = network::Config {
            ipv6: false,
            dns: mixed_dns(),
            interfaces: vec![iface],
        };

        // ACT
        let config = convert(&source);

        // ASSERT
        assert!(config.interfaces[0].ipv4.is_none());
    }

    #[cfg(feature = "ipv6")]
    #[test]
    fn convert_ipv6_static_addresses_and_gateway() {
        // ARRANGE
        let mut iface = interface("eth0", network::InterfaceKind::Ethernet);
        iface.ipv6 = Some(network::Ipv6InterfaceConfig {
            autoconf: true,
            addresses: vec![network::Cidr6 {
                address: "2001:db8::2".parse().expect("valid address"),
                prefix: 64,
            }],
            gateway: Some("2001:db8::1".parse().expect("valid address")),
        });
        let source = network::Config {
            ipv6: true,
            dns: mixed_dns(),
            interfaces: vec![iface],
        };

        // ACT
        let config = convert(&source);

        // ASSERT
        let ipv6 = config.interfaces[0].ipv6.as_ref().expect("ipv6 config");
        assert!(!ipv6.autoconf);
        assert_eq!(
            ipv6.addresses,
            vec![(
                "2001:db8::2".parse::<Ipv6Addr>().expect("valid address"),
                64
            )]
        );
        assert_eq!(
            ipv6.gateway,
            Some("2001:db8::1".parse::<Ipv6Addr>().expect("valid address"))
        );
        assert_eq!(
            ipv6.dns,
            vec![
                "2001:4860:4860::8888"
                    .parse::<Ipv6Addr>()
                    .expect("valid address")
            ]
        );
    }

    #[cfg(feature = "ipv6")]
    #[test]
    fn convert_ipv6_autoconf_requires_ipv6_toggle() {
        // ARRANGE
        let mut iface = interface("eth0", network::InterfaceKind::Ethernet);
        iface.ipv6 = Some(network::Ipv6InterfaceConfig {
            autoconf: true,
            addresses: Vec::new(),
            gateway: None,
        });
        let disabled = network::Config {
            ipv6: false,
            dns: mixed_dns(),
            interfaces: vec![iface.clone()],
        };
        let enabled = network::Config {
            ipv6: true,
            dns: mixed_dns(),
            interfaces: vec![iface],
        };

        // ACT
        let disabled = convert(&disabled);
        let enabled = convert(&enabled);

        // ASSERT
        assert!(disabled.interfaces[0].ipv6.is_none());
        let ipv6 = enabled.interfaces[0].ipv6.as_ref().expect("ipv6 config");
        assert!(ipv6.autoconf);
        assert_eq!(ipv6.addresses, Vec::<(Ipv6Addr, u8)>::new());
        assert_eq!(ipv6.gateway, None);
    }

    #[cfg(feature = "ipv6")]
    #[test]
    fn convert_ipv6_without_autoconf_or_addresses_is_none() {
        // ARRANGE
        let mut iface = interface("eth0", network::InterfaceKind::Ethernet);
        iface.ipv6 = Some(network::Ipv6InterfaceConfig::default());
        let source = network::Config {
            ipv6: true,
            dns: mixed_dns(),
            interfaces: vec![iface],
        };

        // ACT
        let config = convert(&source);

        // ASSERT
        assert!(config.interfaces[0].ipv6.is_none());
    }
}
