#[cfg(test)]
mod tests {
    use std::path::Path;

    use config::error::ConfigError;
    use config::system::{self, API_VERSION, Config, disk, host};

    fn with_version(body: &str) -> String {
        format!("api_version = \"{API_VERSION}\"\n{body}")
    }

    #[test]
    fn config_rejects_unknown_sections() {
        // ARRANGE
        let toml_str = with_version(
            r#"
[host]
name = "muak"
port = 50051

[system]
image = "10.0.2.2:5000/installer:dev"
"#,
        );

        // ACT
        let result = system::parse_from_str(&toml_str);

        // ASSERT
        result.unwrap_err();
    }

    #[test]
    fn config_rejects_legacy_host_release_fields() {
        // ARRANGE
        let toml_str = with_version(
            r#"[host]
name = "muak"
port = 50051
registry = "ghcr.io/muak-os"
version = "v1.0.0"
"#,
        );

        // ACT
        let result = system::parse_from_str(&toml_str);

        // ASSERT
        result.unwrap_err();
    }

    #[test]
    fn serialize_round_trip() {
        // ARRANGE
        let mut config = Config::default();
        config.host.port = 9090;
        config.host.name = "testhost".to_owned();
        config.disk = disk::Selector::device("/dev/nvme0n1");
        config.network.ipv6 = true;
        config.network.dns = vec!["9.9.9.9".parse().unwrap()];
        config.vm.auto_restart = true;

        // ACT
        let serialized = system::serialize(&config).unwrap();
        let restored = system::parse_from_str(&serialized).unwrap();

        // ASSERT
        assert!(serialized.contains(&format!("api_version = \"{API_VERSION}\"")));
        assert_eq!(restored.api_version(), API_VERSION);
        assert_eq!(restored.host.port, 9090);
        assert_eq!(restored.host.name, "testhost");
        assert_eq!(restored.disk, disk::Selector::device("/dev/nvme0n1"));
        assert!(restored.network.ipv6);
        assert_eq!(
            restored.network.dns,
            vec!["9.9.9.9".parse::<core::net::IpAddr>().unwrap()]
        );
        assert!(restored.vm.auto_restart);
    }

    #[test]
    fn parse_from_str_valid() {
        // ARRANGE
        let toml_str = with_version(
            r#"
[host]
name = "myhost"
port = 1234
ntp = "pool.ntp.org"
"#,
        );

        // ACT
        let config = system::parse_from_str(&toml_str).unwrap();

        // ASSERT
        assert_eq!(config.host.name, "myhost");
        assert_eq!(config.host.port, 1234);
    }

    #[test]
    fn parse_from_str_clock_values() {
        // ARRANGE
        let cases = [
            ("auto", host::Clock::Auto),
            ("hypervisor", host::Clock::Hypervisor),
            ("ntp", host::Clock::Ntp),
        ];

        for (value, expected) in cases {
            let toml_str = with_version(&format!(
                "[host]\nname = \"myhost\"\nport = 1234\nclock = {value:?}\nntp = \"pool.ntp.org\"\n"
            ));

            // ACT
            let config = system::parse_from_str(&toml_str).unwrap();

            // ASSERT
            assert_eq!(config.host.clock, expected, "value {value:?}");
        }
    }

    #[test]
    fn parse_from_str_missing_clock_defaults_to_auto() {
        // ARRANGE
        let toml_str =
            with_version("[host]\nname = \"myhost\"\nport = 1234\nntp = \"pool.ntp.org\"\n");

        // ACT
        let config = system::parse_from_str(&toml_str).unwrap();

        // ASSERT
        assert_eq!(config.host.clock, host::Clock::Auto);
    }

    #[test]
    fn parse_from_str_rejects_invalid_clock() {
        // ARRANGE
        let values = ["", "ptp", "Auto"];

        for value in values {
            let toml_str = with_version(&format!(
                "[host]\nname = \"myhost\"\nport = 1234\nclock = {value:?}\nntp = \"pool.ntp.org\"\n"
            ));

            // ACT
            let result = system::parse_from_str(&toml_str);

            // ASSERT
            assert!(result.is_err(), "clock {value:?} should be rejected");
        }
    }

    #[test]
    fn parse_from_str_invalid_format_error() {
        // ACT
        let result = system::parse_from_str("[[[ invalid");

        // ASSERT
        result.unwrap_err();
    }

    #[test]
    fn parse_from_str_rejects_legacy_disks_table() {
        // ARRANGE
        let toml_str = with_version("[[disks]]\nrole = \"system\"\ndevice = \"/dev/sda\"\n");

        // ACT
        let result = system::parse_from_str(&toml_str);

        // ASSERT
        assert!(
            result.is_err(),
            "the legacy [[disks]] table must be rejected"
        );
    }

    #[test]
    fn parse_from_str_validation_error() {
        // ARRANGE
        let invalid = with_version("[host]\nport = 0\n");

        // ACT
        let result = system::parse_from_str(&invalid);

        // ASSERT
        result.unwrap_err();
    }

    #[test]
    fn load_from_path_existing_file() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let content =
            with_version("[host]\nname = \"loaded\"\nport = 7777\nntp = \"pool.ntp.org\"\n");
        std::fs::write(&path, content).unwrap();

        // ACT
        let config = system::load_from_path(&path).unwrap();

        // ASSERT
        assert_eq!(config.host.name, "loaded");
        assert_eq!(config.host.port, 7777);
    }

    #[test]
    fn load_from_path_nonexistent_uses_default() {
        // ARRANGE
        let path = Path::new("/nonexistent/config.toml");

        // ACT
        let config = system::load_from_path(path).unwrap();

        // ASSERT
        config.validate().unwrap();
    }

    #[test]
    fn diff_no_changes() {
        // ARRANGE
        let config = with_version("[host]\nname = \"x\"\nport = 1\n");

        // ACT
        let changes = system::diff(&config, &config).unwrap();

        // ASSERT
        assert_eq!(changes, Vec::<(String, String, String)>::new());
    }

    #[test]
    fn diff_changed_scalar() {
        // ARRANGE
        let before = with_version("[host]\nname = \"alpha\"\nport = 8080\n");
        let after = with_version("[host]\nname = \"beta\"\nport = 8080\n");

        // ACT
        let changes = system::diff(&before, &after).unwrap();

        // ASSERT
        assert_eq!(changes.len(), 1);
        assert_eq!(
            changes.first().map(|change| change.0.as_str()),
            Some("host.name")
        );
        assert!(
            changes
                .first()
                .is_some_and(|change| change.1.contains("alpha"))
        );
        assert!(
            changes
                .first()
                .is_some_and(|change| change.2.contains("beta"))
        );
    }

    #[test]
    fn diff_added_key() {
        // ARRANGE
        let before = with_version("[host]\nport = 1\n\n[network]\nipv6 = false\n");
        let after = with_version("[host]\nport = 1\n\n[network]\nipv6 = true\n");

        // ACT
        let changes = system::diff(&before, &after).unwrap();

        // ASSERT
        let found = changes.iter().any(|change| {
            change.0 == "network.ipv6" && change.1.contains("false") && change.2.contains("true")
        });
        assert!(found, "expected network.ipv6 change, got: {changes:?}");
    }

    #[test]
    fn diff_removed_key() {
        // ARRANGE
        let before = with_version("[host]\nport = 1\n\n[network]\nipv6 = true\n");
        let after = with_version("[host]\nport = 1\n\n[network]\nipv6 = false\n");

        // ACT
        let changes = system::diff(&before, &after).unwrap();

        // ASSERT
        let found = changes.iter().any(|change| {
            change.0 == "network.ipv6" && change.1.contains("true") && change.2.contains("false")
        });
        assert!(found, "expected network.ipv6 change, got: {changes:?}");
    }

    #[test]
    fn diff_section_added_shows_field_changes_against_defaults() {
        // ARRANGE
        let before = with_version("[host]\nport = 1\n");
        let after = with_version("[host]\nport = 1\n\n[network]\nipv6 = true\n");

        // ACT
        let changes = system::diff(&before, &after).unwrap();

        // ASSERT
        assert_eq!(
            changes,
            vec![(
                "network.ipv6".to_owned(),
                "false".to_owned(),
                "true".to_owned()
            )],
            "added sections must diff field-by-field against defaults"
        );
    }

    #[test]
    fn diff_section_removed_shows_field_changes_against_defaults() {
        // ARRANGE
        let before = with_version("[host]\nport = 1\n\n[network]\nipv6 = true\n");
        let after = with_version("[host]\nport = 1\n");

        // ACT
        let changes = system::diff(&before, &after).unwrap();

        // ASSERT
        assert_eq!(
            changes,
            vec![(
                "network.ipv6".to_owned(),
                "true".to_owned(),
                "false".to_owned()
            )],
            "removed sections must diff field-by-field against defaults"
        );
    }

    #[test]
    fn host_config_fields() {
        // ARRANGE
        let mut config = Config::default();
        config.host.extensions = vec!["ext1".to_owned()];
        config.host.clock = host::Clock::Ntp;
        config.host.ntp = "pool.ntp.org".to_owned();
        config.host.secureboot = true;

        // ACT
        let serialized = system::serialize(&config).unwrap();
        let restored = system::parse_from_str(&serialized).unwrap();

        // ASSERT
        assert_eq!(restored.host.extensions, vec!["ext1"]);
        assert_eq!(restored.host.clock, host::Clock::Ntp);
        assert_eq!(restored.host.ntp, "pool.ntp.org");
        assert!(restored.host.secureboot);
    }

    #[test]
    fn release_config_fields() {
        // ARRANGE
        let mut config = Config::default();
        config.release.registry = "ghcr.io/muak-os".to_owned();
        config.release.version = "v1.0.0".to_owned();

        // ACT
        let serialized = system::serialize(&config).unwrap();
        let restored = system::parse_from_str(&serialized).unwrap();

        // ASSERT
        assert_eq!(restored.release.registry, "ghcr.io/muak-os");
        assert_eq!(restored.release.version, "v1.0.0");
    }

    #[test]
    fn rejects_unsupported_api_version() {
        // ARRANGE
        let toml = "api_version = \"muak.dev/config/v999\"\n[host]\nname = \"x\"\nport = 1\n";

        // ACT
        let result = system::parse_from_str(toml);

        // ASSERT
        assert!(matches!(
            result,
            Err(ConfigError::UnsupportedVersion { found, supported })
            if found == "muak.dev/config/v999" && supported == API_VERSION
        ));
    }

    #[test]
    fn rejects_missing_api_version() {
        // ARRANGE
        let toml = "[host]\nname = \"x\"\nport = 1\n";

        // ACT
        let result = system::parse_from_str(toml);

        // ASSERT
        let error = result.expect_err("missing api_version must be rejected");
        assert!(error.to_string().contains("api_version"), "{error}");
    }

    #[test]
    fn plain_deserialize_accepts_supported_api_version() {
        // ARRANGE
        let document = with_version("[host]\nname = \"x\"\nport = 1\n");

        // ACT
        let config: Config =
            toml::from_str(&document).expect("a supported api_version must deserialize");

        // ASSERT
        assert_eq!(config.api_version(), API_VERSION);
    }

    #[test]
    fn plain_deserialize_rejects_unsupported_api_version() {
        // ARRANGE
        let document = "api_version = \"muak.dev/config/v999\"\n[host]\nname = \"x\"\nport = 1\n";

        // ACT
        let error = toml::from_str::<Config>(document)
            .expect_err("an unsupported api_version must not deserialize");

        // ASSERT
        let message = error.to_string();
        assert!(message.contains("api_version"), "{message}");
        assert!(message.contains("muak.dev/config/v999"), "{message}");
    }

    #[test]
    fn plain_deserialize_rejects_missing_api_version() {
        // ARRANGE
        let document = "[host]\nname = \"x\"\nport = 1\n";

        // ACT
        let error = toml::from_str::<Config>(document)
            .expect_err("a missing api_version must not deserialize");

        // ASSERT
        let message = error.to_string();
        assert!(message.contains("api_version"), "{message}");
    }
}
