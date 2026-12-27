//! Shared TLS fixtures for CLI connector tests.

#![cfg(test)]

pub mod http;

use std::io::Write as _;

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
/// # Panics
///
/// Panics when certificate generation or PEM encoding fails.
#[must_use = "the test needs the generated TLS material"]
pub fn material() -> Material {
    let (ca_signer, ca_cert) = pki::cert::generate_ca("Test CA", "Muak").expect("generate CA");
    let ca_pem = pki::pem::encode_cert(&ca_cert).expect("encode CA");
    let ca_key_pem = pki::pem::encode_pkcs8(ca_signer.pkcs8_der()).expect("encode CA key");
    let (server_signer, server_cert) =
        pki::cert::generate_server("muak-server", "Muak", &ca_signer, &ca_cert)
            .expect("generate server cert");
    let server_cert_pem = pki::pem::encode_cert(&server_cert).expect("encode server cert");
    let server_key_pem =
        pki::pem::encode_pkcs8(server_signer.pkcs8_der()).expect("encode server key");
    let (client_key_pem, csr_pem) =
        pki::csr::generate("client", "Muak").expect("generate client CSR");
    let (client_cert, client_fingerprint) =
        pki::csr::sign(&csr_pem, &ca_key_pem, &ca_cert).expect("sign client CSR");
    let client_cert_pem = pki::pem::encode_cert(&client_cert).expect("encode client cert");

    Material {
        ca_pem,
        server_cert_pem,
        server_key_pem,
        client_cert_pem,
        client_key_pem,
        client_fingerprint,
    }
}

fn write_pem(contents: &str) -> NamedTempFile {
    let mut file = NamedTempFile::new().expect("create temp file");
    file.write_all(contents.as_bytes()).expect("write PEM");

    file
}

fn path(file: &NamedTempFile) -> &str {
    file.path().to_str().expect("temp path is UTF-8")
}

/// Writes the TLS material to temporary files and loads a server acceptor.
///
/// # Panics
///
/// Panics when the PEM files cannot be written or loaded.
#[must_use = "the test needs the acceptor and temporary files"]
pub fn loaded_acceptor(
    material: &Material,
) -> (Acceptor, NamedTempFile, NamedTempFile, NamedTempFile) {
    let ca = write_pem(&material.ca_pem);
    let cert = write_pem(&material.server_cert_pem);
    let key = write_pem(&material.server_key_pem);
    let acceptor =
        Acceptor::load(path(&ca), path(&cert), path(&key), ALPN).expect("load TLS config");

    (acceptor, ca, cert, key)
}
