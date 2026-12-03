//! Secure Boot state tests over the status and mismatch tables.

#[cfg(test)]
mod tests {
    use secureboot::{Mismatch, State, Status, mismatch, status};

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
