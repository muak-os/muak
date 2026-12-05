//! Bond vocabulary integration tests.

#[cfg(test)]
mod tests {
    #[cfg(feature = "alloc")]
    use netmodel::LinkSpec;
    #[cfg(feature = "alloc")]
    use netmodel::bond::Config;
    use netmodel::bond::{FailOverMac, Mode, Options};

    #[test]
    fn bond_mode_defaults_to_active_backup() {
        // ARRANGE
        let expected = Mode::ActiveBackup;

        // ACT
        let mode = Mode::default();

        // ASSERT
        assert_eq!(mode, expected);
    }

    #[test]
    fn fail_over_mac_defaults_to_none() {
        // ARRANGE
        let expected = FailOverMac::None;

        // ACT
        let policy = FailOverMac::default();

        // ASSERT
        assert_eq!(policy, expected);
    }

    #[test]
    fn options_default_monitors_every_hundred_milliseconds() {
        // ARRANGE
        let expected = (100, Mode::ActiveBackup, FailOverMac::None);

        // ACT
        let options = Options::default();

        // ASSERT
        assert_eq!(
            (options.miimon, options.mode, options.fail_over_mac),
            expected
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn config_default_matches_options() {
        // ARRANGE
        let options = Options::default();

        // ACT
        let config = Config::default();

        // ASSERT
        assert_eq!(config.miimon, options.miimon);
        assert_eq!(config.mode, options.mode);
        assert_eq!(config.fail_over_mac, options.fail_over_mac);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn bond_params_from_config_keeps_every_option() {
        // ARRANGE
        let config = Config {
            port: Vec::new(),
            mode: Mode::Lacp,
            miimon: 100,
            updelay: 200,
            downdelay: 300,
            fail_over_mac: FailOverMac::Follow,
        };

        // ACT
        let params = Options::from(&config);

        // ASSERT
        assert_eq!(
            params,
            Options {
                mode: Mode::Lacp,
                miimon: 100,
                updelay: 200,
                downdelay: 300,
                fail_over_mac: FailOverMac::Follow,
            }
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn link_spec_from_bond_config_keeps_params() {
        // ARRANGE
        let config = Config {
            port: Vec::new(),
            mode: Mode::Lacp,
            miimon: 100,
            updelay: 200,
            downdelay: 300,
            fail_over_mac: FailOverMac::Active,
        };

        // ACT
        let spec = LinkSpec::from(&config);

        // ASSERT
        assert_eq!(
            spec,
            LinkSpec::Bond {
                options: Options {
                    mode: Mode::Lacp,
                    miimon: 100,
                    updelay: 200,
                    downdelay: 300,
                    fail_over_mac: FailOverMac::Active,
                },
            }
        );
    }
}
