//! Conversion of preflight checks into their API representation.

use api::provision::disks::PreflightCheck;

use crate::check::Check;

/// Converts a preflight check into its API representation.
pub(crate) fn to_api(check: &Check) -> PreflightCheck {
    PreflightCheck {
        name: check.name.to_owned(),
        passed: check.passed,
        detail: check.detail.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_checks_keep_their_outcome() {
        // ARRANGE
        let check = Check::fail("disk_size", "too small".to_owned());

        // ACT
        let api_check = to_api(&check);

        // ASSERT
        assert_eq!(api_check.name, "disk_size");
        assert!(!api_check.passed);
        assert_eq!(api_check.detail, "too small");
    }
}
