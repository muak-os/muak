#[cfg(test)]
mod tests {
    use config::system::Config;
    use config::system::network::InterfaceKind;
    use netmodel::Name;
    use netmodel::bond::{FailOverMac, Mode, PrimaryReselect};

    const API_VERSION: &str = "muak.dev/config/v1-beta";

    fn decoded(body: &str) -> Config {
        let document = format!("api_version = \"{API_VERSION}\"\n{body}");

        toml::from_str(&document).expect("valid network config")
    }

    fn vlan(name: &str, parent: &str, id: u16) -> String {
        format!(
            "\n[[network.interfaces]]\nname = \"{name}\"\ntype = \"vlan\"\nvlan.parent = \"{parent}\"\nvlan.id = {id}\n"
        )
    }

    fn bond(name: &str, ports: &[&str], mode: &str) -> String {
        let ports = ports
            .iter()
            .map(|port| format!("\"{port}\""))
            .collect::<Vec<_>>()
            .join(", ");

        format!(
            "\n[[network.interfaces]]\nname = \"{name}\"\ntype = \"bond\"\nbond.port = [{ports}]\nbond.mode = \"{mode}\"\n"
        )
    }

    #[test]
    fn vlan_without_a_vlan_block_is_rejected() {
        // ARRANGE
        let config = decoded("\n[[network.interfaces]]\nname = \"br0.100\"\ntype = \"vlan\"\n");

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'br0.100' is a vlan but has no vlan block"
        );
    }

    #[test]
    fn vlan_with_a_bridge_block_is_rejected() {
        // ARRANGE
        let config = decoded(
            "\n[[network.interfaces]]\nname = \"br0.100\"\ntype = \"vlan\"\nbridge.port = [\"eth0\"]\nvlan.parent = \"br0\"\nvlan.id = 100\n",
        );

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'br0.100' is a vlan but has a bridge block"
        );
    }

    #[test]
    fn bridge_without_a_bridge_block_is_rejected() {
        // ARRANGE
        let config = decoded("\n[[network.interfaces]]\nname = \"br0\"\ntype = \"bridge\"\n");

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'br0' is a bridge but has no bridge block"
        );
    }

    #[test]
    fn bridge_with_a_vlan_block_is_rejected() {
        // ARRANGE
        let config = decoded(
            "\n[[network.interfaces]]\nname = \"br0\"\ntype = \"bridge\"\nbridge.port = [\"eth0\"]\nvlan.parent = \"eth0\"\nvlan.id = 100\n",
        );

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'br0' is a bridge but has a vlan block"
        );
    }

    #[test]
    fn ethernet_with_a_vlan_block_is_rejected() {
        // ARRANGE
        let config = decoded(
            "\n[[network.interfaces]]\nname = \"eth0\"\ntype = \"ethernet\"\nvlan.parent = \"br0\"\nvlan.id = 100\n",
        );

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'eth0' is an ethernet but has a bridge or vlan block"
        );
    }

    #[test]
    fn ethernet_with_a_bridge_block_is_rejected() {
        // ARRANGE
        let config = decoded(
            "\n[[network.interfaces]]\nname = \"eth0\"\ntype = \"ethernet\"\nbridge.port = [\"eth1\"]\n",
        );

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'eth0' is an ethernet but has a bridge or vlan block"
        );
    }

    #[test]
    fn vlan_parent_cannot_be_itself() {
        // ARRANGE
        let config = decoded(&vlan("br0.100", "br0.100", 100));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'br0.100' cannot be its own vlan parent"
        );
    }

    #[test]
    fn vlan_parent_cycle_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            vlan("br0.100", "br0.200", 100),
            vlan("br0.200", "br0.100", 200)
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'br0.100' is stacked on a vlan parent cycle"
        );
    }

    #[test]
    fn vlan_parent_cycle_outside_the_start_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}{}",
            vlan("br0.100", "br0.200", 100),
            vlan("br0.200", "br0.300", 200),
            vlan("br0.300", "br0.200", 300)
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'br0.100' is stacked on a vlan parent cycle"
        );
    }

    #[test]
    fn duplicate_interface_names_are_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            vlan("br0.100", "br0", 100),
            vlan("br0.100", "br0", 200)
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'br0.100' is declared more than once"
        );
    }

    #[test]
    fn bridge_enslaving_a_vlan_stacked_on_it_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "\n[[network.interfaces]]\nname = \"br0\"\ntype = \"bridge\"\nbridge.port = [\"br0.100\"]\n{}",
            vlan("br0.100", "br0", 100)
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: bridge 'br0' enslaves 'br0.100' which is stacked on it"
        );
    }

    #[test]
    fn vlan_parent_may_be_an_undeclared_nic() {
        // ARRANGE
        let config = decoded(&vlan("eth0.100", "eth0", 100));

        // ACT
        let result = config.network.validate();

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn vlan_on_an_auto_parent_validates() {
        // ARRANGE
        let config = decoded(&vlan("auto.100", "auto", 100));

        // ACT
        let result = config.network.validate();

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn vlan_stacked_on_a_declared_vlan_validates() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            vlan("eth0.100", "eth0", 100),
            vlan("eth0.100.200", "eth0.100", 200)
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn bond_interface_decodes_with_ports_and_mode() {
        // ARRANGE
        let config = decoded(&bond("bond0", &["eno1", "eno2"], "active-backup"));

        // ACT
        let interface = config.network.interfaces.first().expect("bond interface");

        // ASSERT
        assert_eq!(interface.kind, InterfaceKind::Bond);
        let bond = interface.bond.as_ref().expect("bond block");
        assert_eq!(
            bond.port,
            vec![
                Name::new("eno1").expect("valid name"),
                Name::new("eno2").expect("valid name"),
            ]
        );
        assert_eq!(bond.mode, Mode::ActiveBackup);
    }

    #[test]
    fn bond_mode_is_required() {
        // ARRANGE
        let document = format!(
            "api_version = \"{API_VERSION}\"\n\n[[network.interfaces]]\nname = \"bond0\"\ntype = \"bond\"\nbond.port = [\"eno1\"]\n"
        );

        // ACT
        let error = toml::from_str::<Config>(&document).unwrap_err();

        // ASSERT
        assert!(
            error.to_string().contains("missing field `mode`"),
            "{error}"
        );
    }

    #[test]
    fn bond_miimon_defaults_to_one_hundred() {
        // ARRANGE
        let config = decoded(&bond("bond0", &["eno1"], "active-backup"));

        // ACT
        let bond = config.network.interfaces[0]
            .bond
            .as_ref()
            .expect("bond block");

        // ASSERT
        assert_eq!(bond.miimon, 100);
    }

    #[test]
    fn bond_fail_over_mac_defaults_to_none() {
        // ARRANGE
        let config = decoded(&bond("bond0", &["eno1"], "active-backup"));

        // ACT
        let bond = config.network.interfaces[0]
            .bond
            .as_ref()
            .expect("bond block");

        // ASSERT
        assert_eq!(bond.fail_over_mac, FailOverMac::None);
    }

    #[test]
    fn bond_mode_lacp_is_spelled_802_3ad() {
        // ARRANGE
        let config = decoded(&bond("bond0", &["eno1"], "802.3ad"));

        // ACT
        let bond = config.network.interfaces[0]
            .bond
            .as_ref()
            .expect("bond block");

        // ASSERT
        assert_eq!(bond.mode, Mode::Lacp);
    }

    #[test]
    fn bond_primary_reselect_spelling_is_case_sensitive() {
        // ARRANGE
        let document = format!(
            "api_version = \"{API_VERSION}\"\n{}bond.primary_reselect = \"Always\"\n",
            bond("bond0", &["eno1"], "active-backup")
        );

        // ACT
        let error = toml::from_str::<Config>(&document).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("unknown variant"), "{error}");
    }

    #[test]
    fn bond_without_a_bond_block_is_rejected() {
        // ARRANGE
        let config = decoded("\n[[network.interfaces]]\nname = \"bond0\"\ntype = \"bond\"\n");

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' is a bond but has no bond block"
        );
    }

    #[test]
    fn bond_with_a_bridge_block_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}bridge.port = [\"eno1\"]\n",
            bond("bond0", &["eno2"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' is a bond but has a bridge block"
        );
    }

    #[test]
    fn bridge_with_a_bond_block_is_rejected() {
        // ARRANGE
        let config = decoded(
            "\n[[network.interfaces]]\nname = \"br0\"\ntype = \"bridge\"\nbridge.port = [\"eno1\"]\nbond.port = [\"eno2\"]\nbond.mode = \"active-backup\"\n",
        );

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'br0' is a bridge but has a bond block"
        );
    }

    #[test]
    fn bond_with_no_ports_is_rejected() {
        // ARRANGE
        let config = decoded(&bond("bond0", &[], "active-backup"));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' is a bond but has no ports"
        );
    }

    #[test]
    fn bond_with_zero_miimon_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}bond.miimon = 0\n",
            bond("bond0", &["eno1"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' has a miimon of 0 but a bond needs at least 1"
        );
    }

    #[test]
    fn bond_port_cannot_be_the_bond() {
        // ARRANGE
        let config = decoded(&bond("bond0", &["bond0"], "active-backup"));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' lists itself as a bond port"
        );
    }

    #[test]
    fn bond_port_cannot_be_auto() {
        // ARRANGE
        let config = decoded(&bond("bond0", &["auto"], "active-backup"));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' lists 'auto' as a bond port"
        );
    }

    #[test]
    fn bond_with_a_duplicate_port_is_rejected() {
        // ARRANGE
        let config = decoded(&bond("bond0", &["eno1", "eno1"], "active-backup"));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' lists port 'eno1' more than once"
        );
    }

    #[test]
    fn port_in_two_masters_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            bond("bond0", &["eth0"], "active-backup"),
            "\n[[network.interfaces]]\nname = \"br0\"\ntype = \"bridge\"\nbridge.port = [\"eth0\"]\n"
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: port 'eth0' is enslaved to both 'bond0' and 'br0'"
        );
    }

    #[test]
    fn bond_port_with_addresses_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            "\n[[network.interfaces]]\nname = \"eno1\"\ntype = \"ethernet\"\nipv4.addresses = [\"192.168.1.10/24\"]\n",
            bond("bond0", &["eno1"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'eno1' is a bond port but declares ipv4 configuration"
        );
    }

    #[test]
    fn lacp_with_fail_over_mac_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}bond.fail_over_mac = \"active\"\n",
            bond("bond0", &["eno1"], "802.3ad")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' cannot use fail_over_mac 'active' with mode '802.3ad', use active-backup or fail_over_mac = \"none\""
        );
    }

    #[test]
    fn active_backup_with_fail_over_mac_validates() {
        // ARRANGE
        let config = decoded(&format!(
            "{}bond.fail_over_mac = \"follow\"\n",
            bond("bond0", &["eno1"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn bond_primary_must_be_a_port() {
        // ARRANGE
        let config = decoded(&format!(
            "{}bond.primary = \"eno2\"\n",
            bond("bond0", &["eno1"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' sets primary 'eno2' but it is not a bond port"
        );
    }

    #[test]
    fn bond_primary_with_lacp_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}bond.primary = \"eno2\"\n",
            bond("bond0", &["eno1", "eno2"], "802.3ad")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' cannot set primary 'eno2' with mode '802.3ad', use active-backup"
        );
    }

    #[test]
    fn bond_primary_reselect_without_primary_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}bond.primary_reselect = \"failure\"\n",
            bond("bond0", &["eno1"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' sets primary_reselect 'failure' without a primary"
        );
    }

    #[test]
    fn bond_with_primary_and_failure_policy_validates() {
        // ARRANGE
        let config = decoded(&format!(
            "{}bond.primary = \"eno2\"\nbond.primary_reselect = \"failure\"\n",
            bond("bond0", &["eno1", "eno2"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn bond_primary_reselect_defaults_to_always() {
        // ARRANGE
        let config = decoded(&bond("bond0", &["eno1"], "active-backup"));

        // ACT
        let bond = config.network.interfaces[0]
            .bond
            .as_ref()
            .expect("bond block");

        // ASSERT
        assert_eq!(bond.primary, None);
        assert_eq!(bond.primary_reselect, PrimaryReselect::Always);
    }

    #[test]
    fn second_bond_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            bond("bond0", &["eno1"], "active-backup"),
            bond("bond1", &["eno2"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond1' is a second bond, only one bond is supported"
        );
    }

    #[test]
    fn bond_port_cannot_be_a_declared_bridge() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            "\n[[network.interfaces]]\nname = \"br0\"\ntype = \"bridge\"\nbridge.port = [\"eno1\"]\n",
            bond("bond0", &["br0"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' has port 'br0' which is a declared bridge"
        );
    }

    #[test]
    fn bond_enslaving_a_vlan_stacked_on_it_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            bond("bond0", &["bond0.100"], "active-backup"),
            vlan("bond0.100", "bond0", 100)
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: bond 'bond0' enslaves 'bond0.100' which is stacked on it"
        );
    }

    #[test]
    fn bond_on_undeclared_nics_validates() {
        // ARRANGE
        let config = decoded(&bond("bond0", &["eno1", "eno2"], "active-backup"));

        // ACT
        let result = config.network.validate();

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn bridge_over_bond_validates() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            bond("bond0", &["eno1", "eno2"], "active-backup"),
            "\n[[network.interfaces]]\nname = \"br0\"\ntype = \"bridge\"\nbridge.port = [\"bond0\"]\n"
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn bond_with_a_vlan_block_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}vlan.parent = \"br0\"\nvlan.id = 100\n",
            bond("bond0", &["eno1"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' is a bond but has a vlan block"
        );
    }

    #[test]
    fn vlan_with_a_bond_block_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}bond.port = [\"eno1\"]\nbond.mode = \"active-backup\"\n",
            vlan("br0.100", "br0", 100)
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'br0.100' is a vlan but has a bond block"
        );
    }

    #[test]
    fn ethernet_with_a_bond_block_is_rejected() {
        // ARRANGE
        let config = decoded(
            "\n[[network.interfaces]]\nname = \"eth0\"\ntype = \"ethernet\"\nbond.port = [\"eno1\"]\nbond.mode = \"active-backup\"\n",
        );

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'eth0' is an ethernet but has a bond block"
        );
    }

    #[test]
    fn bond_port_with_ipv6_addresses_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            "\n[[network.interfaces]]\nname = \"eno1\"\ntype = \"ethernet\"\nipv6.addresses = [\"2001:db8::1/64\"]\n",
            bond("bond0", &["eno1"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'eno1' is a bond port but declares ipv6 configuration"
        );
    }

    #[test]
    fn bond_port_cannot_be_a_declared_bond() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            bond("bond0", &["bond1"], "active-backup"),
            bond("bond1", &["eno1"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' has port 'bond1' which is a declared bond"
        );
    }

    #[test]
    fn bond_port_cannot_be_a_declared_vlan() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            bond("bond0", &["eth0.100"], "active-backup"),
            vlan("eth0.100", "eth0", 100)
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' has port 'eth0.100' which is a declared vlan"
        );
    }

    #[test]
    fn bond_port_may_be_a_declared_ethernet() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            "\n[[network.interfaces]]\nname = \"eno1\"\ntype = \"ethernet\"\nipv4.dhcp = false\n",
            bond("bond0", &["eno1"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn bond_delays_default_to_zero() {
        // ARRANGE
        let config = decoded(&bond("bond0", &["eno1"], "active-backup"));

        // ACT
        let bond = config.network.interfaces[0]
            .bond
            .as_ref()
            .expect("bond block");

        // ASSERT
        assert_eq!(bond.updelay, 0);
        assert_eq!(bond.downdelay, 0);
    }

    #[test]
    fn two_bridges_sharing_auto_are_rejected() {
        // ARRANGE
        let config = decoded(
            "\n[[network.interfaces]]\nname = \"br0\"\ntype = \"bridge\"\nbridge.port = [\"auto\"]\n\n[[network.interfaces]]\nname = \"br1\"\ntype = \"bridge\"\nbridge.port = [\"auto\"]\n",
        );

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: port 'auto' is enslaved to both 'br0' and 'br1'"
        );
    }

    #[test]
    fn bridge_then_bond_sharing_a_port_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "{}{}",
            "\n[[network.interfaces]]\nname = \"br0\"\ntype = \"bridge\"\nbridge.port = [\"eth0\"]\n",
            bond("bond0", &["eth0"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: port 'eth0' is enslaved to both 'br0' and 'bond0'"
        );
    }

    #[test]
    fn bridge_with_two_ports_is_rejected() {
        // ARRANGE
        let config = decoded(
            "\n[[network.interfaces]]\nname = \"br0\"\ntype = \"bridge\"\nbridge.port = [\"eth0\", \"eth1\"]\n",
        );

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'br0' is a bridge but lists more than one port, a bridge accepts one port"
        );
    }

    #[test]
    fn bond_without_ports_is_rejected() {
        // ARRANGE
        let config = decoded(
            "\n[[network.interfaces]]\nname = \"bond0\"\ntype = \"bond\"\nbond.mode = \"active-backup\"\n",
        );

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'bond0' is a bond but has no ports"
        );
    }

    #[test]
    fn vlan_parent_declared_as_ethernet_validates() {
        // ARRANGE
        let config = decoded(&format!(
            "\n[[network.interfaces]]\nname = \"eth0\"\ntype = \"ethernet\"\n{}",
            vlan("eth0.100", "eth0", 100)
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn two_uplinks_without_a_bond_are_rejected() {
        // ARRANGE
        let config = decoded(
            "\n[[network.interfaces]]\nname = \"eth0\"\ntype = \"ethernet\"\n\n[[network.interfaces]]\nname = \"eth1\"\ntype = \"ethernet\"\n",
        );

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'eth1' is a second uplink, aggregate the ports with a bond"
        );
    }

    #[test]
    fn ethernet_outside_the_bond_is_rejected() {
        // ARRANGE
        let config = decoded(&format!(
            "\n[[network.interfaces]]\nname = \"eth0\"\ntype = \"ethernet\"\n\n[[network.interfaces]]\nname = \"eth1\"\ntype = \"ethernet\"\n{}",
            bond("bond0", &["eth0"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        assert_eq!(
            result.unwrap_err().to_string(),
            "Config validation failed: interface 'eth1' is not a port of bond 'bond0', add it to the bond or remove it"
        );
    }

    #[test]
    fn two_uplinks_with_a_bond_validate() {
        // ARRANGE
        let config = decoded(&format!(
            "\n[[network.interfaces]]\nname = \"eth0\"\ntype = \"ethernet\"\n\n[[network.interfaces]]\nname = \"eth1\"\ntype = \"ethernet\"\n{}",
            bond("bond0", &["eth0", "eth1"], "active-backup")
        ));

        // ACT
        let result = config.network.validate();

        // ASSERT
        result.unwrap();
    }

    #[test]
    fn one_uplink_without_a_bond_validates() {
        // ARRANGE
        let config = decoded("\n[[network.interfaces]]\nname = \"eth0\"\ntype = \"ethernet\"\n");

        // ACT
        let result = config.network.validate();

        // ASSERT
        result.unwrap();
    }
}
