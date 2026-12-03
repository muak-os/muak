//! EFI signature list structures.

use secureboot::siglist::{build_x509, x509_size};

use crate::error::{Result, SboltError};

/// A signature database containing multiple signature lists.
#[derive(Default)]
pub struct SignatureDatabase {
    lists: Vec<Vec<u8>>,
}

impl SignatureDatabase {
    /// Create a new empty signature database.
    #[must_use = "dropping it discards the signature database"]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an X.509 certificate to the database.
    ///
    /// # Errors
    ///
    /// Returns an error if the serialized signature list would exceed `u32`
    /// size limits.
    pub fn add_x509(&mut self, owner: &uefi::Guid, cert_der: &[u8]) -> Result<()> {
        let size = x509_size(cert_der.len())
            .ok_or_else(|| SboltError::EfiVar("signature list size exceeds u32".into()))?;
        let mut list = vec![0_u8; size];
        let firmware_owner = secureboot::variable::Guid::from_bytes(owner.to_bytes());
        build_x509(&firmware_owner, cert_der, &mut list)
            .ok_or_else(|| SboltError::EfiVar("signature list does not fit its buffer".into()))?;
        self.lists.push(list);

        Ok(())
    }

    /// Serialize the database to bytes.
    #[must_use = "callers need the bytes to enroll the database"]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.lists.iter().flatten().copied().collect()
    }

    /// Get the number of signature lists.
    #[must_use = "callers need the count to size the variable"]
    pub const fn len(&self) -> usize {
        self.lists.len()
    }

    /// Check if the database is empty.
    #[must_use = "callers must branch on an empty database"]
    pub const fn is_empty(&self) -> bool {
        self.lists.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use secureboot::siglist::contains_x509;
    use uefi::guid;

    use super::*;

    const TEST_OWNER: uefi::Guid = guid!("12345678-1234-1234-1234-123456789abc");
    const FAKE_CERT: &[u8] = b"fake-x509-cert-der-data";

    #[test]
    fn empty_database() {
        // ACT
        let db = SignatureDatabase::new();

        // ASSERT
        assert!(db.is_empty());
        assert_eq!(db.len(), 0);
        assert_eq!(db.to_bytes(), b"");
    }

    #[test]
    fn add_x509_increments_count() {
        // ARRANGE
        let mut db = SignatureDatabase::new();

        // ACT
        db.add_x509(&TEST_OWNER, FAKE_CERT).expect("add first cert");

        // ASSERT
        assert_eq!(db.len(), 1);
        assert!(!db.is_empty());

        // ACT
        db.add_x509(&TEST_OWNER, b"second-cert")
            .expect("add second cert");

        // ASSERT
        assert_eq!(db.len(), 2);
    }

    #[test]
    fn multi_cert_roundtrip() {
        // ARRANGE
        let cert_a = b"cert-alpha";
        let cert_b = b"cert-bravo";
        let mut db = SignatureDatabase::new();
        db.add_x509(&TEST_OWNER, cert_a).expect("add cert a");
        db.add_x509(&TEST_OWNER, cert_b).expect("add cert b");

        // ACT
        let bytes = db.to_bytes();

        // ASSERT
        assert!(
            contains_x509(&bytes, cert_a),
            "the database must contain the first certificate"
        );
        assert!(
            contains_x509(&bytes, cert_b),
            "the database must contain the second certificate"
        );
    }
}
