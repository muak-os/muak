#[cfg(test)]
mod tests {
    use config::system::Config;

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
}
