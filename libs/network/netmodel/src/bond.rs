//! Bond aggregation modes, MAC policies, and link parameters.

#[cfg(feature = "alloc")]
use alloc::vec::Vec;
use core::fmt;

#[cfg(feature = "alloc")]
use crate::LinkSpec;
use crate::{LinkId, Name};

/// Backend-reported state of a bond link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    /// Identifier of the port the backend reports as active, if any.
    pub active: Option<LinkId>,
}

/// Aggregation mode of a bond link.
///
/// The project defaults to `ActiveBackup`, deliberately unlike the kernel's
/// `balance-rr` default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Mode {
    /// Only one port is active, the others wait as backups.
    #[default]
    #[cfg_attr(feature = "serde", serde(rename = "active-backup"))]
    ActiveBackup,
    /// Ports are aggregated with 802.3ad link aggregation.
    #[cfg_attr(feature = "serde", serde(rename = "802.3ad"))]
    Lacp,
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match *self {
            Self::ActiveBackup => "active-backup",
            Self::Lacp => "802.3ad",
        })
    }
}

/// Policy for the MAC address a bond link presents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum FailOverMac {
    /// The bond keeps the MAC address of the first port.
    #[default]
    None,
    /// The bond takes over the MAC address of the active port.
    Active,
    /// The active port takes over the MAC address of the bond.
    Follow,
}

impl fmt::Display for FailOverMac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match *self {
            Self::None => "none",
            Self::Active => "active",
            Self::Follow => "follow",
        })
    }
}

/// Policy for when the primary port wins back the active role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum PrimaryReselect {
    /// The primary takes over whenever it comes up.
    #[default]
    Always,
    /// The primary takes over only when its speed and duplex beat the active port.
    Better,
    /// The primary takes over only when the active port fails.
    Failure,
}

impl fmt::Display for PrimaryReselect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match *self {
            Self::Always => "always",
            Self::Better => "better",
            Self::Failure => "failure",
        })
    }
}

/// Allocation-free parameters of an aggregated link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Aggregation mode of the link.
    pub mode: Mode,
    /// Link monitoring interval in milliseconds.
    pub miimon: u32,
    /// Delay before a port is considered up, in milliseconds.
    pub updelay: u32,
    /// Delay before a port is considered down, in milliseconds.
    pub downdelay: u32,
    /// Policy for the MAC address the bond presents.
    pub fail_over_mac: FailOverMac,
    /// Port that must be active whenever it is available.
    pub primary: Option<Name>,
    /// Policy for when the primary port wins back the active role.
    pub primary_reselect: PrimaryReselect,
}

/// Bond-specific configuration.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Member ports aggregated by the bond.
    pub port: Vec<Name>,
    /// Aggregation mode of the link.
    pub mode: Mode,
    /// Link monitoring interval in milliseconds.
    pub miimon: u32,
    /// Delay before a port is considered up, in milliseconds.
    pub updelay: u32,
    /// Delay before a port is considered down, in milliseconds.
    pub downdelay: u32,
    /// Policy for the MAC address the bond presents.
    pub fail_over_mac: FailOverMac,
    /// Port that must be active whenever it is available.
    pub primary: Option<Name>,
    /// Policy for when the primary port wins back the active role.
    pub primary_reselect: PrimaryReselect,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            miimon: 100,
            updelay: 0,
            downdelay: 0,
            fail_over_mac: FailOverMac::default(),
            primary: None,
            primary_reselect: PrimaryReselect::default(),
        }
    }
}

#[cfg(feature = "alloc")]
impl Default for Config {
    fn default() -> Self {
        Self {
            port: Vec::new(),
            mode: Mode::default(),
            miimon: 100,
            updelay: 0,
            downdelay: 0,
            fail_over_mac: FailOverMac::default(),
            primary: None,
            primary_reselect: PrimaryReselect::default(),
        }
    }
}

#[cfg(feature = "alloc")]
impl From<&Config> for Options {
    fn from(config: &Config) -> Self {
        Self {
            mode: config.mode,
            miimon: config.miimon,
            updelay: config.updelay,
            downdelay: config.downdelay,
            fail_over_mac: config.fail_over_mac,
            primary: config.primary,
            primary_reselect: config.primary_reselect,
        }
    }
}

#[cfg(feature = "alloc")]
impl From<&Config> for LinkSpec {
    fn from(config: &Config) -> Self {
        Self::Bond {
            options: Options::from(config),
        }
    }
}
