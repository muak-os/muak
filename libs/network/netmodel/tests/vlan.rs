//! VLAN vocabulary integration tests.

#[cfg(test)]
mod tests {
    #[cfg(feature = "alloc")]
    use netmodel::BridgeConfig;
    use netmodel::error::VlanIdError;
    use netmodel::{LinkSpec, Name, VlanConfig, VlanId};

    #[test]
    fn vlan_id_accepts_the_full_range() {
        // ARRANGE
        let lowest = VlanId::MIN;
        let highest = VlanId::MAX;

        // ACT
        let low = VlanId::try_from(lowest);
        let high = VlanId::try_from(highest);

        // ASSERT
        assert_eq!(low.expect("lowest id").get(), 1);
        assert_eq!(high.expect("highest id").get(), 4094);
    }

    #[test]
    fn vlan_id_rejects_reserved_values() {
        // ARRANGE
        let reserved = [0, 4095, u16::MAX];

        // ACT
        let results: Vec<_> = reserved
            .iter()
            .map(|&value| VlanId::try_from(value))
            .collect();

        // ASSERT
        for (&value, result) in reserved.iter().zip(results) {
            assert_eq!(result.unwrap_err(), VlanIdError::OutOfRange(value));
        }
    }

    #[test]
    fn vlan_id_display_matches_the_number() {
        // ARRANGE
        let id = VlanId::try_from(100).expect("valid id");

        // ACT / ASSERT
        assert_eq!(id.to_string(), "100");
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn link_spec_from_bridge_config_keeps_stp() {
        // ARRANGE
        let config = BridgeConfig {
            port: Vec::new(),
            stp: true,
        };

        // ACT
        let spec = LinkSpec::from(&config);

        // ASSERT
        assert_eq!(spec, LinkSpec::Bridge { stp: true });
    }

    #[test]
    fn link_spec_from_vlan_config_keeps_parent_and_id() {
        // ARRANGE
        let parent = Name::new("eth0").expect("valid name");
        let id = VlanId::try_from(100).expect("valid id");
        let config = VlanConfig { parent, id };

        // ACT
        let spec = LinkSpec::from(&config);

        // ASSERT
        assert_eq!(spec, LinkSpec::Vlan { parent, id });
    }
}
