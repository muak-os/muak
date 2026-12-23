//! Address family exposure integration tests.

#[cfg(test)]
mod tests {
    #[cfg(feature = "alloc")]
    use netmodel::{Families, InterfaceConfig, InterfaceKind, Ipv4Config, Ipv6Config, Name};

    #[cfg(feature = "alloc")]
    fn config_with(ipv4: Option<Ipv4Config>, ipv6: Option<Ipv6Config>) -> InterfaceConfig {
        InterfaceConfig {
            name: Name::new("eth0").expect("valid name"),
            kind: InterfaceKind::Ethernet,
            ipv4,
            ipv6,
            bridge: None,
            vlan: None,
            bond: None,
        }
    }

    #[cfg(feature = "alloc")]
    fn configured_ipv4() -> Ipv4Config {
        Ipv4Config {
            dhcp: true,
            ..Default::default()
        }
    }

    #[cfg(feature = "alloc")]
    fn configured_ipv6() -> Ipv6Config {
        Ipv6Config {
            autoconf: true,
            ..Default::default()
        }
    }

    #[cfg(feature = "alloc")]
    const fn families_empty_in_const(config: &InterfaceConfig) -> bool {
        config.families().is_empty()
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn families_mask_disabled_features_for_dual_family_config() {
        // ARRANGE
        let config = config_with(Some(configured_ipv4()), Some(configured_ipv6()));
        let expected_v4 = if cfg!(feature = "ipv4") {
            config.ipv4.as_ref()
        } else {
            None
        };
        let expected_v6 = if cfg!(feature = "ipv6") {
            config.ipv6.as_ref()
        } else {
            None
        };

        // ACT
        let families = config.families();

        // ASSERT
        assert_eq!(families.v4, expected_v4);
        assert_eq!(families.v6, expected_v6);
        assert_eq!(
            families.is_empty(),
            !cfg!(any(feature = "ipv4", feature = "ipv6"))
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn families_stay_empty_for_unconfigured_interfaces() {
        // ARRANGE
        let config = config_with(None, None);

        // ACT
        let families = config.families();

        // ASSERT
        assert!(families.v4.is_none());
        assert!(families.v6.is_none());
        assert!(families.is_empty());
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn families_expose_only_the_enabled_configured_family() {
        // ARRANGE
        let v4_only = config_with(Some(configured_ipv4()), None);
        let v6_only = config_with(None, Some(configured_ipv6()));
        let expected_v4 = if cfg!(feature = "ipv4") {
            v4_only.ipv4.as_ref()
        } else {
            None
        };
        let expected_v6 = if cfg!(feature = "ipv6") {
            v6_only.ipv6.as_ref()
        } else {
            None
        };

        // ACT
        let v4_families = v4_only.families();
        let v6_families = v6_only.families();

        // ASSERT
        assert_eq!(v4_families.v4, expected_v4);
        assert!(v4_families.v6.is_none());
        assert_eq!(v4_families.is_empty(), !cfg!(feature = "ipv4"));
        assert_eq!(v6_families.v6, expected_v6);
        assert!(v6_families.v4.is_none());
        assert_eq!(v6_families.is_empty(), !cfg!(feature = "ipv6"));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn families_can_be_used_in_const_context() {
        // ARRANGE
        let config = config_with(Some(configured_ipv4()), Some(configured_ipv6()));

        // ACT
        let families = config.families();
        let const_empty = families_empty_in_const(&config);

        // ASSERT
        assert_eq!(const_empty, families.is_empty());
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn families_default_is_empty() {
        // ARRANGE
        let expected = (None, None);

        // ACT
        let families: Families<'_> = Families::default();

        // ASSERT
        assert_eq!((families.v4, families.v6), expected);
        assert!(families.is_empty());
    }
}
