//! Client CSR fingerprinting and signing with the installed CA.

use std::path::{Path, PathBuf};

use anyhow::Result;
use pki::pem;

use crate::secrets;

/// Computes the fingerprint of the public key of a CSR.
pub(crate) fn fingerprint(csr_pem: &str) -> pki::error::Result<String> {
    pki::csr::compute_fingerprint(csr_pem)
}

/// Signs a client CSR with the CA, returning the certificate PEM and its fingerprint.
pub(crate) fn sign(csr_pem: &str) -> Result<(String, String)> {
    let ca_key_pem = std::fs::read_to_string(key_path())
        .map_err(|error| anyhow::anyhow!("CA key not found: {error}"))?;
    let ca_cert_pem =
        ca_cert_pem().map_err(|error| anyhow::anyhow!("CA cert not found: {error}"))?;
    let ca_cert = pem::decode_cert(&ca_cert_pem)?;

    let (cert, fingerprint) = pki::csr::sign(csr_pem, &ca_key_pem, &ca_cert)?;
    let cert_pem = pem::encode_cert(&cert)?;

    Ok((cert_pem, fingerprint))
}

/// Returns the PEM of the CA certificate that signed the client certificates.
pub(crate) fn ca_cert_pem() -> Result<String> {
    let pem = std::fs::read_to_string(cert_path())?;

    Ok(pem)
}

fn key_path() -> PathBuf {
    Path::new(secrets::DIR).join("ca.key")
}

fn cert_path() -> PathBuf {
    Path::new(secrets::DIR).join("ca.crt")
}
