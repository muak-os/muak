//! Bond aggregation modes, MAC policies, and link parameters.

#[cfg(feature = "alloc")]
use alloc::vec::Vec;
use core::fmt;

#[cfg(feature = "alloc")]
use crate::{LinkSpec, Name};

/// Kernel-visible state of a bond link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    /// Kernel interface index of the port the kernel reports as active, if any.
    pub active: Option<u32>,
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
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            miimon: 100,
            updelay: 0,
            downdelay: 0,
            fail_over_mac: FailOverMac::default(),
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
