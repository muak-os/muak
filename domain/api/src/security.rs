//! Secure boot state wire types.

use serde::{Deserialize, Serialize};

/// Secure boot enablement state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecureBootState {
    /// State could not be determined.
    Unspecified,
    /// Secure boot is disabled.
    Disabled,
    /// Secure boot is enabled.
    Enabled,
    /// Secure boot changes are pending.
    Pending,
}

/// Deviation between secure boot configuration and firmware state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecureBootDeviation {
    /// Deviation could not be determined.
    Unspecified,
    /// No deviation exists.
    None,
    /// Configuration enables secure boot without keys.
    ConfigEnabledNoKeys,
    /// Keys remain after secure boot was disabled.
    KeysRemain,
    /// Secure boot is enforcing while disabled in configuration.
    EnforcingWhileDisabled,
}

/// Reported secure boot state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Secure boot enablement state.
    pub secure_boot: SecureBootState,
    /// Whether setup mode is active.
    pub setup_mode: bool,
    /// Whether secure boot is enabled in configuration.
    pub config_enabled: bool,
    /// Deviation between configuration and firmware.
    pub deviation: SecureBootDeviation,
}
