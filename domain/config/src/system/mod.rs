//! Immutable host system configuration.

pub mod disk;
pub mod host;
pub mod network;
pub mod release;
pub mod vm;

mod diff;
mod store;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::codec::{Codec as _, Toml};
use crate::error::{ConfigError, Result};

/// Path to the system config file on disk.
pub const CONFIG_PATH: &str = "/run/state/config.toml";
/// File extension for system config files.
pub const CONFIG_EXTENSION: &str = "toml";

/// Schema version of the system config document.
pub const API_VERSION: &str = "muak.dev/config/v1-beta";

pub(crate) const DEFAULT_CONFIG: &str = include_str!("../../default.toml");

/// Top-level system configuration covering host, disk, network, and VM settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Schema version of this document.
    pub api_version: String,
    /// Host-level configuration (name, ports, extensions, etc.).
    #[serde(default)]
    pub host: host::Config,
    /// Release-level configuration (registry and catalog version).
    #[serde(default)]
    pub release: release::Config,
    /// Disk selector for the system disk.
    #[serde(default, skip_serializing_if = "disk::Selector::is_empty")]
    pub disk: disk::Selector,
    /// Network configuration (interfaces, DNS, IPv6).
    #[serde(default)]
    pub network: network::Config,
    /// Virtual machine configuration.
    #[serde(default)]
    pub vm: vm::Config,
}

impl Default for Config {
    fn default() -> Self {
        toml::from_str(DEFAULT_CONFIG).unwrap_or_else(|_| Config {
            api_version: API_VERSION.to_owned(),
            host: host::Config::default(),
            release: release::Config::default(),
            disk: disk::Selector::default(),
            network: network::Config::default(),
            vm: vm::Config::default(),
        })
    }
}

impl Config {
    /// Returns `true` when both configs describe the same system.
    #[must_use = "callers must branch on whether the system changed"]
    pub fn same_as(&self, other: &Config) -> bool {
        self.api_version == other.api_version
            && self.host.same_as(&other.host)
            && self.release == other.release
            && self.disk == other.disk
            && self.network == other.network
            && self.vm == other.vm
    }

    /// Validates that required fields are present and sensible.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::ValidationError`] when a required field is missing or has an unsupported value.
    pub fn validate(&self) -> Result<()> {
        if self.host.name.is_empty() {
            return Err(ConfigError::ValidationError(
                "host.name must be specified".to_owned(),
            ));
        }
        if self.host.port == 0 {
            return Err(ConfigError::ValidationError(
                "host.port must be greater than 0".to_owned(),
            ));
        }
        if !matches!(self.host.clock.as_str(), "" | "auto" | "hypervisor" | "ntp") {
            return Err(ConfigError::ValidationError(
                "host.clock must be one of \"auto\", \"hypervisor\" or \"ntp\"".to_owned(),
            ));
        }
        if self.host.ntp.is_empty() && self.host.clock != "hypervisor" {
            return Err(ConfigError::ValidationError(
                "host.ntp must be specified".to_owned(),
            ));
        }
        self.network.validate()
    }

    /// Validates that the config is complete enough for installation.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::ValidationError`] when required installation fields are missing.
    pub fn validate_for_install(&self) -> Result<()> {
        self.validate()?;
        if self.release.version.is_empty() {
            return Err(ConfigError::ValidationError(
                "release.version must be set".to_owned(),
            ));
        }
        disk::validate_for_install(&self.disk)
    }

    /// Validates that the config is acceptable for an update operation.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::ValidationError`] when the requested config changes immutable fields or the base
    /// validation fails.
    pub fn validate_for_update(&self, installed: &Config) -> Result<()> {
        self.validate()?;
        if self.release.version.is_empty() {
            return Err(ConfigError::ValidationError(
                "release.version must be set".to_owned(),
            ));
        }
        disk::validate_immutable(&self.disk, &installed.disk)?;

        Ok(())
    }
}

/// Returns the global system configuration.
///
/// # Errors
///
/// Returns [`ConfigError::NotInitialized`] when [`init()`] has not been called.
pub fn config() -> Result<&'static Config> {
    store::config()
}

/// Returns the global host configuration.
///
/// # Errors
///
/// Returns [`ConfigError::NotInitialized`] when [`init()`] has not been called.
pub fn host() -> Result<&'static host::Config> {
    store::host()
}

/// Returns the global release configuration.
///
/// # Errors
///
/// Returns [`ConfigError::NotInitialized`] when [`init()`] has not been called.
pub fn release() -> Result<&'static release::Config> {
    store::release()
}

/// Returns the global network configuration.
///
/// # Errors
///
/// Returns [`ConfigError::NotInitialized`] when [`init()`] has not been called.
pub fn network() -> Result<&'static network::Config> {
    store::network()
}

/// Returns the global VM configuration.
///
/// # Errors
///
/// Returns [`ConfigError::NotInitialized`] when [`init()`] has not been called.
pub fn vm() -> Result<&'static vm::Config> {
    store::vm()
}

/// Returns the global system configuration, or `None` before [`init()`].
#[must_use = "callers must handle the config not being initialised"]
pub fn try_config() -> Option<&'static Config> {
    store::try_config()
}

/// Initializes the host config.
///
/// # Errors
///
/// Returns an error when loading or validating the config from [`CONFIG_PATH`] fails, or when the config was already
/// initialized.
pub fn init() -> Result<()> {
    store::init()
}

/// Serializes a [`Config`] to a string.
///
/// # Errors
///
/// Returns an error when the config cannot be encoded to TOML.
pub fn serialize(config: &Config) -> Result<String> {
    store::serialize(config)
}

/// Serializes the default system configuration to a string.
#[must_use = "callers need the serialised text that gets written"]
pub fn serialize_default() -> String {
    store::serialize_default()
}

/// Parses a [`Config`] from a string, validating it.
///
/// # Errors
///
/// Returns an error when parsing fails, the schema version is unsupported, or validation fails.
pub fn parse_from_str(contents: &str) -> Result<Config> {
    store::parse_from_str(contents)
}

/// Diffs two config strings, returning `(field_path, before, after)` for each changed field.
///
/// # Errors
///
/// Returns an error when either document cannot be decoded or uses an unsupported schema version.
pub fn diff(before: &str, after: &str) -> Result<Vec<(String, String, String)>> {
    diff::changes(before, after)
}

/// Loads system config from a file, falling back to defaults if not found.
///
/// # Errors
///
/// Returns an error when the file exists but cannot be read or decoded.
pub fn load_from_path(path: &Path) -> Result<Config> {
    store::load_from_path(path)
}

/// Deserializes a [`Config`], rejecting unsupported schema versions.
pub(crate) fn decode(contents: &str) -> Result<Config> {
    let config: Config = Toml::decode(contents)?;
    if config.api_version != API_VERSION {
        return Err(ConfigError::UnsupportedVersion {
            found: config.api_version,
            supported: API_VERSION.to_owned(),
        });
    }

    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_config_serialization() {
        // ARRANGE
        let config = Config::default();

        // ACT
        let serialized = Toml::encode(&config).unwrap();
        let deserialized: Config = Toml::decode(&serialized).unwrap();

        // ASSERT
        assert_eq!(config.host.port, deserialized.host.port);
    }

    #[test]
    fn validation_success() {
        // ARRANGE
        let mut config = Config::default();
        config.host.port = 8080;
        config.release.version = "v1.0.0".to_owned();
        config.disk = disk::Selector::device("/dev/sda");

        // ACT & ASSERT
        config.validate().unwrap();
        config.validate_for_install().unwrap();
    }

    #[test]
    fn validation_failure_empty_version_install() {
        // ARRANGE
        let mut config = Config::default();
        config.host.port = 8080;
        config.disk = disk::Selector::device("/dev/sda");

        // ACT & ASSERT
        assert!(config.validate_for_install().is_err());
    }

    #[test]
    fn validation_failure_port_zero() {
        // ARRANGE
        let mut config = Config::default();
        config.host.port = 0;

        // ACT & ASSERT
        assert!(config.validate().is_err());
    }

    #[test]
    fn validation_failure_empty_disk_install() {
        // ARRANGE
        let mut config = Config::default();
        config.host.port = 8080;
        config.release.version = "v1.0.0".to_owned();
        config.disk = disk::Selector::default();

        // ACT
        let error = config.validate_for_install().unwrap_err();

        // ASSERT
        assert!(
            error
                .to_string()
                .contains("requires a device or at least one matcher"),
            "{error}"
        );
    }

    #[test]
    fn parse_from_str_invalid_toml() {
        // ACT & ASSERT
        let result = Toml::decode::<Config>("invalid toml");
        result.unwrap_err();
    }

    #[test]
    fn serialize_default() {
        // ACT
        let default_str = Toml::encode(&Config::default()).unwrap();
        let config: Config = Toml::decode(&default_str).unwrap();

        // ASSERT
        config.validate().unwrap();
    }

    #[test]
    fn validate_for_update_rejects_system_disk_change() {
        // ARRANGE
        let mut installed = Config::default();
        installed.host.port = 8080;
        installed.release.version = "v1.0.0".to_owned();
        installed.disk = disk::Selector::device("/dev/sda");

        let mut requested = installed.clone();
        requested.disk = disk::Selector::device("/dev/sdb");

        // ACT & ASSERT
        assert!(requested.validate_for_update(&installed).is_err());
    }

    #[test]
    fn validate_for_update_allows_secureboot_false_to_true() {
        // ARRANGE
        let mut installed = Config::default();
        installed.host.port = 8080;
        installed.release.version = "v1.0.0".to_owned();
        installed.host.secureboot = false;

        let mut requested = installed.clone();
        requested.host.secureboot = true;

        // ACT & ASSERT
        requested.validate_for_update(&installed).unwrap();
    }

    #[test]
    fn validate_for_update_allows_secureboot_true_to_false() {
        // ARRANGE
        let mut installed = Config::default();
        installed.host.port = 8080;
        installed.release.version = "v1.0.0".to_owned();
        installed.host.secureboot = true;

        let mut requested = installed.clone();
        requested.host.secureboot = false;

        // ACT & ASSERT
        requested.validate_for_update(&installed).unwrap();
    }

    #[test]
    fn validate_for_update_allows_secureboot_unchanged_false() {
        // ARRANGE
        let mut installed = Config::default();
        installed.host.port = 8080;
        installed.release.version = "v1.0.0".to_owned();
        installed.host.secureboot = false;

        // ACT & ASSERT
        installed.clone().validate_for_update(&installed).unwrap();
    }

    #[test]
    fn validate_for_update_allows_secureboot_unchanged_true() {
        // ARRANGE
        let mut installed = Config::default();
        installed.host.port = 8080;
        installed.release.version = "v1.0.0".to_owned();
        installed.host.secureboot = true;

        // ACT & ASSERT
        installed.clone().validate_for_update(&installed).unwrap();
    }

    #[test]
    fn validate_for_update_rejects_empty_version() {
        // ARRANGE
        let mut installed = Config::default();
        installed.host.port = 8080;
        installed.release.version = "v1.0.0".to_owned();

        let mut requested = installed.clone();
        requested.release.version = String::new();

        // ACT
        let result = requested.validate_for_update(&installed);

        // ASSERT
        assert!(result.is_err());
    }

    #[test]
    fn validation_failure_empty_ntp() {
        // ARRANGE
        let mut config = Config::default();
        config.host.port = 8080;
        config.host.ntp = String::new();

        // ACT & ASSERT
        assert!(config.validate().is_err());
    }

    #[test]
    fn validation_accepts_hypervisor_clock_without_ntp() {
        // ARRANGE
        let mut config = Config::default();
        config.host.clock = "hypervisor".to_owned();
        config.host.ntp = String::new();

        // ACT
        let result = config.validate();

        // ASSERT
        assert!(
            result.is_ok(),
            "hypervisor clock must not require host.ntp: {result:?}"
        );
    }

    #[test]
    fn validation_failure_unknown_clock() {
        // ARRANGE
        let mut config = Config::default();
        config.host.clock = "ptp".to_owned();

        // ACT & ASSERT
        assert!(config.validate().is_err());
    }

    #[test]
    fn validation_failure_empty_name() {
        // ARRANGE
        let mut config = Config::default();
        config.host.name = String::new();
        config.host.port = 8080;

        // ACT & ASSERT
        assert!(config.validate().is_err());
    }

    #[test]
    fn validation_propagates_network_interface_errors() {
        // ARRANGE
        let mut config = Config::default();
        config.network.interfaces.push(network::InterfaceConfig {
            name: netmodel::Name::new("br1").expect("valid name"),
            kind: network::InterfaceKind::Bridge,
            ipv4: None,
            ipv6: None,
            bridge: None,
            vlan: None,
            bond: None,
        });

        // ACT
        let result = config.validate();

        // ASSERT
        let message = result.unwrap_err().to_string();
        assert!(message.contains("br1"), "{message}");
    }

    #[test]
    fn default_matches_default_config() {
        let from: Config = Toml::decode(DEFAULT_CONFIG).unwrap();
        let from_default = Config::default();

        let encoded = Toml::encode(&from).unwrap();
        let default_str = Toml::encode(&from_default).unwrap();
        assert_eq!(
            encoded, default_str,
            "Default impl has drifted from default config"
        );
    }

    #[test]
    fn same_as_accepts_identical_configs() {
        // ARRANGE
        let config = Config::default();
        let other = Config::default();

        // ACT
        let same = config.same_as(&other);

        // ASSERT
        assert!(same, "identical configs must compare equal");
    }

    #[test]
    fn same_as_detects_disk_change() {
        // ARRANGE
        let installed = Config {
            disk: disk::Selector::device("/dev/sda"),
            ..Config::default()
        };
        let requested = Config {
            disk: disk::Selector::device("/dev/sdb"),
            ..Config::default()
        };

        // ACT
        let same = requested.same_as(&installed);

        // ASSERT
        assert!(!same, "system disk device changes must be detected");
    }

    #[test]
    fn same_as_ignores_extension_order() {
        // ARRANGE
        let mut installed = Config::default();
        installed.host.extensions = vec!["alpha".to_owned(), "beta".to_owned()];
        let mut requested = Config::default();
        requested.host.extensions = vec!["beta".to_owned(), "alpha".to_owned()];

        // ACT
        let same = requested.same_as(&installed);

        // ASSERT
        assert!(same, "extension ordering must not matter");
    }

    #[test]
    fn same_as_detects_extension_change() {
        // ARRANGE
        let mut installed = Config::default();
        installed.host.extensions = vec!["alpha".to_owned(), "beta".to_owned()];
        let mut requested = Config::default();
        requested.host.extensions = vec!["alpha".to_owned(), "gamma".to_owned()];

        // ACT
        let same = requested.same_as(&installed);

        // ASSERT
        assert!(!same, "extension changes must be detected");
    }

    #[test]
    fn same_as_detects_version_change() {
        // ARRANGE
        let installed = Config::default();
        let mut requested = installed.clone();
        requested.release.version = "v2.0.0".to_owned();

        // ACT
        let same = requested.same_as(&installed);

        // ASSERT
        assert!(!same, "version changes must be detected");
    }

    #[test]
    fn same_as_detects_name_change() {
        // ARRANGE
        let installed = Config::default();
        let mut requested = installed.clone();
        requested.host.name = "other".to_owned();

        // ACT
        let same = requested.same_as(&installed);

        // ASSERT
        assert!(!same, "name changes must be detected");
    }

    #[test]
    fn same_as_detects_port_change() {
        // ARRANGE
        let installed = Config::default();
        let mut requested = installed.clone();
        requested.host.port = installed.host.port.wrapping_add(1);

        // ACT
        let same = requested.same_as(&installed);

        // ASSERT
        assert!(!same, "port changes must be detected");
    }

    #[test]
    fn same_as_detects_network_change() {
        // ARRANGE
        let installed = Config::default();
        let mut requested = installed.clone();
        requested.network.ipv6 = !installed.network.ipv6;

        // ACT
        let same = requested.same_as(&installed);

        // ASSERT
        assert!(!same, "network changes must be detected");
    }

    #[test]
    fn same_as_detects_vm_change() {
        // ARRANGE
        let installed = Config::default();
        let mut requested = installed.clone();
        requested.vm.auto_restart = !installed.vm.auto_restart;

        // ACT
        let same = requested.same_as(&installed);

        // ASSERT
        assert!(!same, "vm changes must be detected");
    }

    #[test]
    fn same_as_detects_api_version_change() {
        // ARRANGE
        let installed = Config::default();
        let mut requested = installed.clone();
        requested.api_version = "muak.dev/config/v999".to_owned();

        // ACT
        let same = requested.same_as(&installed);

        // ASSERT
        assert!(!same, "api_version changes must be detected");
    }
}
