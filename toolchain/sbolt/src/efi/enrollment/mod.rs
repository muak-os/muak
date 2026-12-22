//! Platform-independent Secure Boot firmware variable enrollment and removal.

mod checks;
mod removal;

use checks::{
    verify_database, verify_database_absent, verify_key_exchange_key,
    verify_key_exchange_key_absent, verify_platform_key, verify_platform_key_absent,
};
use der::Encode as _;
use firmware::error::FirmwareError;
use firmware::variable::{Id, Store, Update};
use removal::delete_signed_variable;
use secureboot::{query, variables};
use uefi::runtime::VariableAttributes;
use x509_cert::Certificate;

use super::{authvar, siglist};
use crate::error::{Result, SboltError};
use crate::keys::{hierarchy, rsa2048};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SigningAuthority {
    PlatformKey,
    KeyExchangeKey,
}

/// Enroll the complete key hierarchy into UEFI firmware.
///
/// # Errors
///
/// Returns an error if firmware variable storage is unavailable, the system is
/// not in Setup Mode, certificate encoding fails, any variable write fails, or a
/// written variable is not confirmed by reading it back.
pub fn enroll<S: Store<Error = FirmwareError>>(
    store: &S,
    hierarchy: &hierarchy::Bundle,
) -> Result<()> {
    let ready = store
        .prepare()
        .map_err(|source| SboltError::FirmwareContext {
            context: "prepare efivarfs",
            source,
        })?;
    if !ready {
        return Err(SboltError::Context("efivarfs not available"));
    }

    let setup_mode = query::setup_mode(store).map_err(|source| SboltError::ReadVariable {
        name: "SetupMode",
        source,
    })?;
    if !setup_mode {
        return Err(SboltError::Context(
            "system is not in Setup Mode, cannot enroll keys",
        ));
    }

    let db_sigdb = certificate_database(&hierarchy.owner_guid, &hierarchy.db.certificate)?;
    let kek_sigdb = certificate_database(&hierarchy.owner_guid, &hierarchy.kek.certificate)?;
    let pk_sigdb = certificate_database(&hierarchy.owner_guid, &hierarchy.pk.certificate)?;

    write_signed_variable(
        store,
        variables::DB,
        &db_sigdb.to_bytes(),
        hierarchy,
        SigningAuthority::KeyExchangeKey,
        "failed to enroll db",
    )?;
    verify_database(store, hierarchy)?;
    write_signed_variable(
        store,
        variables::KEK,
        &kek_sigdb.to_bytes(),
        hierarchy,
        SigningAuthority::PlatformKey,
        "failed to enroll KEK",
    )?;
    verify_key_exchange_key(store, hierarchy)?;
    write_signed_variable(
        store,
        variables::PK,
        &pk_sigdb.to_bytes(),
        hierarchy,
        SigningAuthority::PlatformKey,
        "failed to enroll PK",
    )?;

    verify_platform_key(store, hierarchy)
}

/// Remove the Platform Key and leave Secure Boot enforcement.
///
/// # Errors
///
/// Returns an error if firmware variable storage is unavailable, the Platform Key cannot
/// be deleted, or the firmware still reports an enrolled Platform Key after the removal.
pub fn unenroll<S: Store<Error = FirmwareError>>(
    store: &S,
    hierarchy: &hierarchy::Bundle,
) -> Result<()> {
    let ready = store
        .prepare()
        .map_err(|source| SboltError::FirmwareContext {
            context: "prepare efivarfs",
            source,
        })?;
    if !ready {
        return Err(SboltError::Context("efivarfs not available"));
    }

    delete_signed_variable(
        store,
        variables::PK,
        hierarchy,
        SigningAuthority::PlatformKey,
        "failed to remove PK",
    )?;

    verify_platform_key_absent(store)
}

/// Remove the complete key hierarchy from UEFI firmware.
///
/// # Errors
///
/// Returns an error if firmware variable storage is unavailable, the Platform
/// Key, db, or KEK cannot be deleted, or the firmware still reports an enrolled
/// Platform Key, db, or KEK after the removal.
pub fn clear<S: Store<Error = FirmwareError>>(
    store: &S,
    hierarchy: &hierarchy::Bundle,
) -> Result<()> {
    unenroll(store, hierarchy)?;

    delete_signed_variable(
        store,
        variables::DB,
        hierarchy,
        SigningAuthority::KeyExchangeKey,
        "failed to remove db",
    )?;
    verify_database_absent(store)?;
    delete_signed_variable(
        store,
        variables::KEK,
        hierarchy,
        SigningAuthority::PlatformKey,
        "failed to remove KEK",
    )?;

    verify_key_exchange_key_absent(store)
}

pub(super) fn write_signed_variable<S: Store<Error = FirmwareError>>(
    store: &S,
    id: Id,
    payload: &[u8],
    hierarchy: &hierarchy::Bundle,
    authority: SigningAuthority,
    context: &'static str,
) -> Result<()> {
    let (signer, certificate) = signer_and_certificate(hierarchy, authority);
    let attributes = authenticated_variable_attributes();
    let vendor_guid = uefi::Guid::from_bytes(id.vendor_guid().to_bytes());
    let update = authvar::sign(
        id.name(),
        &vendor_guid,
        attributes,
        payload,
        signer,
        certificate,
    )?;

    store
        .write(Update::new(id, attributes.bits(), &update))
        .map_err(|source| SboltError::FirmwareContext { context, source })
}

fn certificate_database(
    owner_guid: &uefi::Guid,
    certificate: &Certificate,
) -> Result<siglist::SignatureDatabase> {
    let cert_der = certificate.to_der()?;
    let mut sigdb = siglist::SignatureDatabase::new();
    sigdb.add_x509(owner_guid, &cert_der)?;

    Ok(sigdb)
}

const fn signer_and_certificate(
    hierarchy: &hierarchy::Bundle,
    authority: SigningAuthority,
) -> (&rsa2048::Signer, &Certificate) {
    match authority {
        SigningAuthority::PlatformKey => (&hierarchy.pk.signer, &hierarchy.pk.certificate),
        SigningAuthority::KeyExchangeKey => (&hierarchy.kek.signer, &hierarchy.kek.certificate),
    }
}

const fn authenticated_variable_attributes() -> VariableAttributes {
    VariableAttributes::NON_VOLATILE
        .union(VariableAttributes::BOOTSERVICE_ACCESS)
        .union(VariableAttributes::RUNTIME_ACCESS)
        .union(VariableAttributes::TIME_BASED_AUTHENTICATED_WRITE_ACCESS)
}

#[cfg(test)]
mod tests {
    use core::cell::RefCell;

    use secureboot::variables::{DB, PK};

    use super::*;

    #[derive(Default)]
    struct RecordingWrites {
        writes: RefCell<Vec<(Id, Vec<u8>)>>,
    }

    impl RecordingWrites {
        fn writes(&self) -> Vec<(Id, Vec<u8>)> {
            self.writes.borrow().clone()
        }
    }

    impl Store for RecordingWrites {
        type Error = FirmwareError;

        fn exists(&self, _id: &Id) -> bool {
            false
        }

        fn is_available(&self) -> bool {
            true
        }

        fn is_boot(&self) -> bool {
            true
        }

        fn prepare(&self) -> core::result::Result<bool, FirmwareError> {
            Ok(true)
        }

        fn read<V: FnMut(&[u8]) -> bool>(
            &self,
            _id: &Id,
            _visit: &mut V,
        ) -> core::result::Result<bool, FirmwareError> {
            Ok(false)
        }

        fn write(&self, update: Update<'_>) -> core::result::Result<(), FirmwareError> {
            self.writes
                .borrow_mut()
                .push((*update.id(), update.data().to_vec()));

            Ok(())
        }
    }

    #[test]
    fn certificate_database_builds_single_x509_list() {
        // ARRANGE
        let hierarchy =
            hierarchy::Bundle::generate("Certificate Database").expect("generate hierarchy");

        // ACT
        let database = certificate_database(&hierarchy.owner_guid, &hierarchy.db.certificate)
            .expect("build certificate database");

        // ASSERT
        assert_eq!(database.len(), 1);
        assert_ne!(database.to_bytes(), b"");
    }

    #[test]
    fn write_signed_variable_writes_payload_for_each_authority() {
        // ARRANGE
        let store = RecordingWrites::default();
        let hierarchy =
            hierarchy::Bundle::generate("Write Signed Variable").expect("generate hierarchy");
        let content = b"content";

        // ACT
        write_signed_variable(
            &store,
            PK,
            content,
            &hierarchy,
            SigningAuthority::PlatformKey,
            "write PK signed variable",
        )
        .expect("write PK signed variable");
        write_signed_variable(
            &store,
            DB,
            content,
            &hierarchy,
            SigningAuthority::KeyExchangeKey,
            "write db signed variable",
        )
        .expect("write db signed variable");
        let writes = store.writes();

        // ASSERT
        assert_eq!(writes.len(), 2);
        assert_eq!(writes.first().map(|&(id, ref _payload)| id), Some(PK));
        assert_eq!(writes.get(1).map(|&(id, ref _payload)| id), Some(DB));
        assert!(
            writes
                .iter()
                .all(|&(_id, ref payload)| payload.ends_with(content))
        );
    }

    #[test]
    fn signer_and_certificate_maps_each_authority_to_its_certificate() {
        // ARRANGE
        let hierarchy =
            hierarchy::Bundle::generate("Signing Authority").expect("generate hierarchy");
        let pk_der = hierarchy
            .pk
            .certificate
            .to_der()
            .expect("encode pk certificate");
        let kek_der = hierarchy
            .kek
            .certificate
            .to_der()
            .expect("encode kek certificate");

        // ACT
        let (_, platform_key) = signer_and_certificate(&hierarchy, SigningAuthority::PlatformKey);
        let (_, key_exchange_key) =
            signer_and_certificate(&hierarchy, SigningAuthority::KeyExchangeKey);

        // ASSERT
        assert_eq!(
            platform_key
                .to_der()
                .expect("encode platform key certificate"),
            pk_der
        );
        assert_eq!(
            key_exchange_key
                .to_der()
                .expect("encode key exchange key certificate"),
            kek_der
        );
    }

    #[test]
    fn authenticated_variable_attributes_match_secure_boot_requirements() {
        // ARRANGE
        let required = VariableAttributes::NON_VOLATILE
            .union(VariableAttributes::BOOTSERVICE_ACCESS)
            .union(VariableAttributes::RUNTIME_ACCESS)
            .union(VariableAttributes::TIME_BASED_AUTHENTICATED_WRITE_ACCESS);

        // ACT
        let actual = authenticated_variable_attributes();

        // ASSERT
        assert_eq!(actual, required);
    }
}
