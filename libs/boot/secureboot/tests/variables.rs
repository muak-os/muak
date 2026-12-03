//! Secure Boot variable identifier tests.

#[cfg(test)]
mod tests {
    use firmware::variable::{EFI_GLOBAL_VARIABLE, EFI_IMAGE_SECURITY_DATABASE};
    use secureboot::variables::{DB, PK};

    #[test]
    fn variable_ids_use_expected_namespaces() {
        // ACT & ASSERT
        assert_eq!(PK.name(), "PK");
        assert_eq!(PK.vendor_guid(), &EFI_GLOBAL_VARIABLE);
        assert_eq!(DB.name(), "db");
        assert_eq!(DB.vendor_guid(), &EFI_IMAGE_SECURITY_DATABASE);
    }
}
