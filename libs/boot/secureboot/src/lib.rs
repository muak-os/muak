//! No std, safe, allocation-free UEFI Secure Boot core.
//!
//! The crate owns the firmware variable port, the Secure Boot posture readers,
//! the EFI signature list codec, and the install assessment. It performs no
//! platform access of its own, so callers supply a [`variable::Store`].

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod posture;
pub mod siglist;
pub mod variable;

use posture::State;

/// Secure Boot intent requested by configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    /// Secure Boot is not requested.
    Disabled,
    /// Secure Boot enforcement and key enrollment are requested.
    Enabled,
}

impl Intent {
    /// Maps the `secureboot` configuration flag to an intent.
    #[must_use = "callers must branch on the requested intent"]
    pub const fn from_enabled(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}

/// Result of comparing one firmware posture signal with the intent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Firmware agrees with the requested intent.
    Passed,
    /// Firmware enforces Secure Boot while the configuration disables it.
    EnforcingWhileDisabled,
    /// Firmware is in User Mode, so keys cannot be enrolled.
    NotInSetupMode,
}

impl Outcome {
    /// Returns whether the outcome allows an install to continue.
    #[must_use = "callers must branch on whether the check passed"]
    pub const fn passed(self) -> bool {
        matches!(self, Self::Passed)
    }
}

/// Assessment of the firmware posture against the requested intent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Assessment {
    /// Secure Boot state could not be read from firmware.
    Unreadable,
    /// Secure Boot state was read and compared with the intent.
    Evaluated {
        /// Enforcement check outcome.
        enforcement: Outcome,
        /// Setup Mode check outcome.
        setup_mode: Outcome,
    },
}

/// Assesses the firmware posture against the requested intent.
///
/// A missing state means firmware could not be read, which never passes.
#[must_use = "callers must branch on the assessed posture"]
pub const fn assess(intent: Intent, state: Option<&State>) -> Assessment {
    let Some(state) = state else {
        return Assessment::Unreadable;
    };

    match intent {
        Intent::Enabled => Assessment::Evaluated {
            enforcement: Outcome::Passed,
            setup_mode: if state.setup_mode {
                Outcome::Passed
            } else {
                Outcome::NotInSetupMode
            },
        },
        Intent::Disabled => Assessment::Evaluated {
            enforcement: if state.enabled {
                Outcome::EnforcingWhileDisabled
            } else {
                Outcome::Passed
            },
            setup_mode: Outcome::Passed,
        },
    }
}
