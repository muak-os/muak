//! No std, safe, allocation-free UEFI Secure Boot core.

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
    /// Our keys are not enrolled, so this system does not own Secure Boot.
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

#[cfg(test)]
mod tests {
    use super::{Mismatch, State, Status, mismatch, status};

    #[test]
    fn status_follows_firmware_flags_and_key_ownership() {
        // ARRANGE
        let enforcing = State {
            enabled: true,
            setup_mode: false,
            pk_present: true,
        };
        let pending = State {
            enabled: false,
            setup_mode: false,
            pk_present: true,
        };
        let disabled = State {
            enabled: false,
            setup_mode: true,
            pk_present: false,
        };

        // ACT & ASSERT
        assert_eq!(status(&enforcing, true), Status::Enabled);
        assert_eq!(status(&enforcing, false), Status::Enabled);
        assert_eq!(status(&pending, true), Status::Pending);
        assert_eq!(status(&pending, false), Status::Disabled);
        assert_eq!(status(&disabled, false), Status::Disabled);
    }

    #[test]
    fn pending_requires_our_platform_key() {
        // ARRANGE
        let foreign_pk = State {
            enabled: false,
            setup_mode: false,
            pk_present: true,
        };

        // ACT
        let status = status(&foreign_pk, false);

        // ASSERT
        assert_eq!(status, Status::Disabled, "a foreign PK must not be pending");
    }

    #[test]
    fn mismatch_reports_config_and_firmware_disagreement() {
        // ARRANGE
        let enforcing = State {
            enabled: true,
            setup_mode: false,
            pk_present: true,
        };
        let pending = State {
            enabled: false,
            setup_mode: false,
            pk_present: true,
        };
        let disabled = State {
            enabled: false,
            setup_mode: true,
            pk_present: false,
        };

        // ACT & ASSERT
        assert_eq!(mismatch(true, &enforcing, true), None);
        assert_eq!(mismatch(true, &pending, true), None);
        assert_eq!(mismatch(false, &disabled, false), None);
        assert_eq!(
            mismatch(true, &disabled, false),
            Some(Mismatch::NotEnrolled)
        );
        assert_eq!(mismatch(false, &pending, true), Some(Mismatch::KeysRemain));
        assert_eq!(
            mismatch(false, &enforcing, true),
            Some(Mismatch::EnforcingWhileDisabled)
        );
    }

    #[test]
    fn mismatch_ignores_foreign_keys_when_disabled() {
        // ARRANGE
        let foreign_pk = State {
            enabled: false,
            setup_mode: false,
            pk_present: true,
        };

        // ACT
        let deviation = mismatch(false, &foreign_pk, false);

        // ASSERT
        assert_eq!(
            deviation, None,
            "foreign keys must not report a leftover key"
        );
    }
}
