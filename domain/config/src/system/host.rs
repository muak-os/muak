//! Host-level settings (name, ports, etc.).

use core::fmt::{Display, Formatter, Result as FmtResult};
use core::str::FromStr;

use serde::{Deserialize, Serialize};

/// Clock source used to set the system time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Clock {
    /// Hypervisor clock when available, NTP otherwise.
    #[default]
    Auto,
    /// Hypervisor clock only (`/dev/ptp0`).
    Hypervisor,
    /// NTP only.
    Ntp,
}

impl Clock {
    /// Returns the configuration name of this clock source.
    #[must_use = "callers need the configuration name"]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Hypervisor => "hypervisor",
            Self::Ntp => "ntp",
        }
    }

    /// Returns whether this clock source requires an NTP server.
    #[must_use = "callers must branch on whether an NTP server is required"]
    pub const fn needs_ntp(self) -> bool {
        !matches!(self, Self::Hypervisor)
    }
}

impl Display for Clock {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str(self.as_str())
    }
}

impl FromStr for Clock {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "auto" => Ok(Self::Auto),
            "hypervisor" => Ok(Self::Hypervisor),
            "ntp" => Ok(Self::Ntp),
            other => Err(format!(
                "unknown clock '{other}' (expected \"auto\", \"hypervisor\" or \"ntp\")"
            )),
        }
    }
}

/// Host-level configuration for the Muak system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Hostname for this machine.
    pub name: String,
    /// Additional system extension images.
    pub extensions: Vec<String>,
    /// Whether Secure Boot is enabled.
    pub secureboot: bool,
    /// API port to control the machine.
    pub port: u16,
    /// Which clock to set the system time from.
    #[serde(default)]
    pub clock: Clock,
    /// NTP server address for time synchronization.
    pub ntp: String,
}

impl Config {
    /// Returns `true` when both host configuration are semantically equivalent.
    #[must_use = "callers must branch on whether the host changed"]
    pub fn same_as(&self, other: &Config) -> bool {
        let mut normalized = self.clone();
        let mut other_normalized = other.clone();
        normalized.extensions.sort();
        other_normalized.extensions.sort();

        normalized == other_normalized
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_defaults_to_auto() {
        // ARRANGE
        let clock = Clock::default();

        // ACT & ASSERT
        assert_eq!(clock, Clock::Auto);
    }

    #[test]
    fn clock_as_str_and_display_use_serde_names() {
        // ARRANGE
        let cases = [
            (Clock::Auto, "auto"),
            (Clock::Hypervisor, "hypervisor"),
            (Clock::Ntp, "ntp"),
        ];

        for (clock, expected) in cases {
            // ACT
            let name = clock.as_str();
            let displayed = clock.to_string();

            // ASSERT
            assert_eq!(name, expected);
            assert_eq!(displayed, expected);
        }
    }

    #[test]
    fn clock_from_str_parses_known_names() {
        // ARRANGE
        let cases = [
            ("auto", Clock::Auto),
            ("hypervisor", Clock::Hypervisor),
            ("ntp", Clock::Ntp),
        ];

        for (name, expected) in cases {
            // ACT
            let parsed = name.parse::<Clock>();

            // ASSERT
            assert_eq!(parsed.ok(), Some(expected), "name {name:?}");
        }
    }

    #[test]
    fn clock_from_str_rejects_empty_and_unknown_names() {
        // ARRANGE
        let names = ["", "ptp", "Auto"];

        for name in names {
            // ACT
            let parsed = name.parse::<Clock>();

            // ASSERT
            assert!(parsed.is_err(), "name {name:?} should be rejected");
        }
    }

    #[test]
    fn clock_needs_ntp_only_for_non_hypervisor() {
        // ARRANGE
        let cases = [
            (Clock::Auto, true),
            (Clock::Hypervisor, false),
            (Clock::Ntp, true),
        ];

        for (clock, expected) in cases {
            // ACT
            let needs_ntp = clock.needs_ntp();

            // ASSERT
            assert_eq!(needs_ntp, expected, "clock {clock}");
        }
    }

    #[test]
    fn config_missing_clock_parses_as_auto() {
        // ARRANGE
        let document = "name = \"host\"\nport = 50051\nntp = \"pool.ntp.org\"\n";

        // ACT
        let config: Config = toml::from_str(document).unwrap();

        // ASSERT
        assert_eq!(config.clock, Clock::Auto);
    }
}
