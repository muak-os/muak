use der::Encode as _;
use firmware::error::FirmwareError;
use firmware::variable::{Id, Store};
use secureboot::{query, siglist, variables};
use x509_cert::Certificate;

use crate::error::{Result, SboltError};
use crate::keys::hierarchy;

pub(super) fn verify_database<S: Store<Error = FirmwareError>>(
    store: &S,
    hierarchy: &hierarchy::Bundle,
) -> Result<()> {
    verify_enrolled(
        store,
        variables::DB,
        &certificate_der(&hierarchy.db.certificate)?,
        "db",
    )
}

pub(super) fn verify_key_exchange_key<S: Store<Error = FirmwareError>>(
    store: &S,
    hierarchy: &hierarchy::Bundle,
) -> Result<()> {
    verify_enrolled(
        store,
        variables::KEK,
        &certificate_der(&hierarchy.kek.certificate)?,
        "KEK",
    )
}

pub(super) fn verify_platform_key<S: Store<Error = FirmwareError>>(
    store: &S,
    hierarchy: &hierarchy::Bundle,
) -> Result<()> {
    let present = query::pk_present(store).map_err(|source| SboltError::ReadVariable {
        name: "PK presence",
        source,
    })?;
    if !present {
        return Err(SboltError::KeyAbsent { key: "PK" });
    }

    let certificate = certificate_der(&hierarchy.pk.certificate)?;
    let matches = query::platform_key_matches(store, &certificate).map_err(|source| {
        SboltError::ReadVariable {
            name: "enrolled PK",
            source,
        }
    })?;

    if !matches {
        return Err(SboltError::KeyMismatch { key: "PK" });
    }

    Ok(())
}

pub(super) fn verify_database_absent<S: Store<Error = FirmwareError>>(store: &S) -> Result<()> {
    verify_absent(store, variables::DB, "db")
}

pub(super) fn verify_key_exchange_key_absent<S: Store<Error = FirmwareError>>(
    store: &S,
) -> Result<()> {
    verify_absent(store, variables::KEK, "KEK")
}

pub(super) fn verify_platform_key_absent<S: Store<Error = FirmwareError>>(store: &S) -> Result<()> {
    verify_absent(store, variables::PK, "Platform Key")
}

fn verify_absent<S: Store<Error = FirmwareError>>(
    store: &S,
    id: Id,
    label: &'static str,
) -> Result<()> {
    let present = query::present(store, &id).map_err(|source| SboltError::ReadVariable {
        name: label,
        source,
    })?;
    if present {
        return Err(SboltError::StillEnrolled { key: label });
    }

    Ok(())
}

fn verify_enrolled<S: Store<Error = FirmwareError>>(
    store: &S,
    id: Id,
    certificate: &[u8],
    label: &'static str,
) -> Result<()> {
    let mut matcher = siglist::Matcher::new(certificate);
    let present = store
        .read(&id, &mut |chunk| {
            matcher.feed(chunk);
            !matcher.matched()
        })
        .map_err(|source| SboltError::ReadVariable {
            name: label,
            source,
        })?;

    if !present {
        return Err(SboltError::KeyAbsent { key: label });
    }

    if !matcher.matched() {
        return Err(SboltError::KeyMismatch { key: label });
    }

    Ok(())
}

fn certificate_der(certificate: &Certificate) -> Result<Vec<u8>> {
    Ok(certificate.to_der()?)
}
