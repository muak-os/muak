//! Firmware variable identifiers used by Secure Boot.

use firmware::variable::{EFI_GLOBAL_VARIABLE, EFI_IMAGE_SECURITY_DATABASE, Id};

/// Secure Boot enabled flag variable.
pub const SECURE_BOOT: Id = Id::new("SecureBoot", EFI_GLOBAL_VARIABLE);

/// Setup Mode flag variable.
pub const SETUP_MODE: Id = Id::new("SetupMode", EFI_GLOBAL_VARIABLE);

/// Platform Key variable.
pub const PK: Id = Id::new("PK", EFI_GLOBAL_VARIABLE);

/// Key Exchange Key variable.
pub const KEK: Id = Id::new("KEK", EFI_GLOBAL_VARIABLE);

/// Signature database variable.
pub const DB: Id = Id::new("db", EFI_IMAGE_SECURITY_DATABASE);

#[cfg(test)]
mod tests {
    use firmware::variable::{EFI_GLOBAL_VARIABLE, EFI_IMAGE_SECURITY_DATABASE};

    use super::{DB, PK};

    #[test]
    fn variable_ids_use_expected_namespaces() {
        // ACT & ASSERT
        assert_eq!(PK.name(), "PK");
        assert_eq!(PK.vendor_guid(), &EFI_GLOBAL_VARIABLE);
        assert_eq!(DB.name(), "db");
        assert_eq!(DB.vendor_guid(), &EFI_IMAGE_SECURITY_DATABASE);
    }
}
