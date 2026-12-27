//! Shared TLS fixtures for CLI connector tests.

#![warn(missing_docs)]

pub mod http;

use std::io::Write as _;

use anyhow::{Context as _, Result};
use tempfile::NamedTempFile;
use tls_server::server::Acceptor;

const ALPN_H2: &[u8] = b"h2";
const ALPN: &[&[u8]] = &[ALPN_H2];

/// PEM-encoded and fingerprint TLS material for a test CA, server, and client.
pub struct Material {
    /// PEM-encoded CA certificate.
    pub ca_pem: String,
    /// PEM-encoded server certificate.
    pub server_cert_pem: String,
    /// PEM-encoded server PKCS#8 private key.
    pub server_key_pem: String,
    /// PEM-encoded client certificate.
    pub client_cert_pem: String,
    /// PEM-encoded client PKCS#8 private key.
    pub client_key_pem: String,
    /// Hex fingerprint of the client certificate.
    pub client_fingerprint: String,
}

/// Generates the CA, server, and client TLS material used by connector tests.
///
/// # Errors
///
/// Returns an error when certificate generation or PEM encoding fails.
pub fn material() -> Result<Material> {
    let (ca_signer, ca_cert) = pki::cert::generate_ca("Test CA", "Muak")?;
    let ca_pem = pki::pem::encode_cert(&ca_cert)?;
    let ca_key_pem = pki::pem::encode_pkcs8(ca_signer.pkcs8_der())?;
    let (server_signer, server_cert) =
        pki::cert::generate_server("muak-server", "Muak", &ca_signer, &ca_cert)?;
    let server_cert_pem = pki::pem::encode_cert(&server_cert)?;
    let server_key_pem = pki::pem::encode_pkcs8(server_signer.pkcs8_der())?;
    let (client_key_pem, csr_pem) = pki::csr::generate("client", "Muak")?;
    let (client_cert, client_fingerprint) = pki::csr::sign(&csr_pem, &ca_key_pem, &ca_cert)?;
    let client_cert_pem = pki::pem::encode_cert(&client_cert)?;

    Ok(Material {
        ca_pem,
        server_cert_pem,
        server_key_pem,
        client_cert_pem,
        client_key_pem,
        client_fingerprint,
    })
}

fn write_pem(contents: &str) -> Result<NamedTempFile> {
    let mut file = NamedTempFile::new()?;
    file.write_all(contents.as_bytes())?;

    Ok(file)
}

fn path(file: &NamedTempFile) -> Result<&str> {
    file.path().to_str().context("temp path is UTF-8")
}

/// Writes the TLS material to temporary files and loads a server acceptor.
///
/// # Errors
///
/// Returns an error when the PEM files cannot be written or loaded.
pub fn loaded_acceptor(
    material: &Material,
) -> Result<(Acceptor, NamedTempFile, NamedTempFile, NamedTempFile)> {
    let ca = write_pem(&material.ca_pem)?;
    let cert = write_pem(&material.server_cert_pem)?;
    let key = write_pem(&material.server_key_pem)?;
    let acceptor = Acceptor::load(path(&ca)?, path(&cert)?, path(&key)?, ALPN)?;

    Ok((acceptor, ca, cert, key))
}
