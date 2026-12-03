//! No std, safe, allocation-free UEFI Secure Boot core.
//!
//! The crate owns the Secure Boot state vocabulary, the firmware variable
//! readers, the EFI signature list codec, and the install assessment. It
//! performs no platform access of its own, so callers supply a firmware
//! variable store from [`firmware::variable`].
//!
//! - [`variables`] holds the firmware variable identifiers.
//! - [`query`] reads the firmware state from a variable store.
//! - [`siglist`] encodes and searches EFI signature lists.
//! - [`assessment`] compares the firmware state with the requested intent.
//! - the root holds the state vocabulary: [`State`], [`Status`], [`Mismatch`],
//!   [`status`], and [`mismatch`].

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod assessment;
pub mod query;
pub mod siglist;
pub mod variables;

/// Snapshot of Secure Boot firmware state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct State {
    /// Secure Boot enforcement is enabled.
    pub enabled: bool,
    /// Firmware is in Setup Mode, meaning no Platform Key is enrolled.
    pub setup_mode: bool,
    /// A Platform Key is present.
    pub pk_present: bool,
}

/// Secure Boot enforcement state reported by firmware.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Firmware is enforcing Secure Boot.
    Enabled,
    /// Our keys are enrolled but enforcement is not active yet.
    Pending,
    /// Our keys are not enrolled, so Muak does not own Secure Boot.
    Disabled,
}

/// Disagreement between the configured intent and the firmware state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mismatch {
    /// Configuration enables Secure Boot but our Platform Key is not enrolled.
    NotEnrolled,
    /// Configuration disables Secure Boot but our Platform Key is still enrolled.
    KeysRemain,
    /// Configuration disables Secure Boot but firmware still enforces it.
    EnforcingWhileDisabled,
}

/// Derives the Secure Boot status, treating only our Platform Key as enrolled.
#[must_use = "callers must branch on the Secure Boot status"]
pub const fn status(state: &State, ours: bool) -> Status {
    if state.enabled {
        Status::Enabled
    } else if ours {
        Status::Pending
    } else {
        Status::Disabled
    }
}

/// Describes how config disagrees with our keys in firmware, if at all.
#[must_use = "callers must handle config disagreeing with the enrolled keys"]
pub const fn mismatch(config_enabled: bool, state: &State, ours: bool) -> Option<Mismatch> {
    match (config_enabled, state.enabled, ours) {
        (true, _, false) => Some(Mismatch::NotEnrolled),
        (false, true, _) => Some(Mismatch::EnforcingWhileDisabled),
        (false, false, true) => Some(Mismatch::KeysRemain),
        _ => None,
    }
}
