use der::Encode as _;
use firmware::variable::{Id, Store};
use secureboot::{query, siglist, variables};
use x509_cert::Certificate;

use crate::error::{Result, SboltError};
use crate::keys::hierarchy;

pub(super) fn verify_database<S: Store>(store: &S, hierarchy: &hierarchy::Bundle) -> Result<()> {
    verify_enrolled(
        store,
        variables::DB,
        &certificate_der(&hierarchy.db.certificate, "db")?,
        "db",
    )
}

pub(super) fn verify_key_exchange_key<S: Store>(
    store: &S,
    hierarchy: &hierarchy::Bundle,
) -> Result<()> {
    verify_enrolled(
        store,
        variables::KEK,
        &certificate_der(&hierarchy.kek.certificate, "KEK")?,
        "KEK",
    )
}

pub(super) fn verify_platform_key<S: Store>(
    store: &S,
    hierarchy: &hierarchy::Bundle,
) -> Result<()> {
    let present = query::pk_present(store)
        .map_err(|e| SboltError::EfiVar(format!("read PK presence: {e}")))?;
    if !present {
        return Err(SboltError::EfiVar("PK is absent after enrollment".into()));
    }

    let certificate = certificate_der(&hierarchy.pk.certificate, "PK")?;
    let matches = query::platform_key_matches(store, &certificate)
        .map_err(|e| SboltError::EfiVar(format!("read enrolled PK: {e}")))?;

    if !matches {
        return Err(SboltError::EfiVar(
            "enrolled PK does not contain the signing certificate".into(),
        ));
    }

    Ok(())
}

pub(super) fn verify_database_absent<S: Store>(store: &S) -> Result<()> {
    verify_absent(store, variables::DB, "db")
}

pub(super) fn verify_key_exchange_key_absent<S: Store>(store: &S) -> Result<()> {
    verify_absent(store, variables::KEK, "KEK")
}

pub(super) fn verify_platform_key_absent<S: Store>(store: &S) -> Result<()> {
    verify_absent(store, variables::PK, "Platform Key")
}

fn verify_absent<S: Store>(store: &S, id: Id, label: &str) -> Result<()> {
    let present =
        query::present(store, &id).map_err(|e| SboltError::EfiVar(format!("read {label}: {e}")))?;
    if present {
        return Err(SboltError::EfiVar(format!(
            "firmware still reports an enrolled {label} after removal"
        )));
    }

    Ok(())
}

fn verify_enrolled<S: Store>(store: &S, id: Id, certificate: &[u8], label: &str) -> Result<()> {
    let mut matcher = siglist::Matcher::new(certificate);
    let present = store
        .read(&id, &mut |chunk| {
            matcher.feed(chunk);
            !matcher.matched()
        })
        .map_err(|e| SboltError::EfiVar(format!("read {label}: {e}")))?;

    if !present {
        return Err(SboltError::EfiVar(format!(
            "{label} is absent after enrollment"
        )));
    }

    if !matcher.matched() {
        return Err(SboltError::EfiVar(format!(
            "enrolled {label} does not contain the signing certificate"
        )));
    }

    Ok(())
}

fn certificate_der(certificate: &Certificate, label: &str) -> Result<Vec<u8>> {
    certificate
        .to_der()
        .map_err(|e| SboltError::EfiVar(format!("encode enrolled {label} cert: {e}")))
}
