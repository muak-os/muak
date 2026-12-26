//! Integration tests for TLS config loading, TOFU/pinning, ALPN, mTLS, and errors.

#![cfg(test)]

use std::io::Write as _;

use pki::{cert, csr, pem};
use tempfile::NamedTempFile;
use x509_cert::der::Encode as _;

pub(crate) struct Material {
    pub(crate) ca_pem: String,
    pub(crate) server_cert_pem: String,
    pub(crate) server_key_pem: String,
    pub(crate) client_cert_pem: String,
    pub(crate) client_key_pem: String,
    pub(crate) client_fingerprint: String,
    pub(crate) client_cert_der: Vec<u8>,
    pub(crate) ca_cert_der: Vec<u8>,
}

pub(crate) fn material() -> Material {
    let (ca_signer, ca_cert) = cert::generate_ca("Test CA", "Muak").expect("generate CA");
    let ca_pem = pem::encode_cert(&ca_cert).expect("encode CA cert");
    let ca_key_pem = pem::encode_pkcs8(ca_signer.pkcs8_der()).expect("encode CA key");

    let (server_signer, server_cert) =
        cert::generate_server("muak-server", "Muak", &ca_signer, &ca_cert)
            .expect("generate server cert");
    let server_cert_pem = pem::encode_cert(&server_cert).expect("encode server cert");
    let server_key_pem = pem::encode_pkcs8(server_signer.pkcs8_der()).expect("encode server key");

    let (client_key_pem, csr_pem) = csr::generate("client", "Muak").expect("generate client CSR");
    let (client_cert, client_fingerprint) =
        csr::sign(&csr_pem, &ca_key_pem, &ca_cert).expect("sign client CSR");
    let client_cert_pem = pem::encode_cert(&client_cert).expect("encode client cert");
    let client_cert_der = client_cert.to_der().expect("encode client cert DER");
    let ca_cert_der = ca_cert.to_der().expect("encode CA cert DER");

    Material {
        ca_pem,
        server_cert_pem,
        server_key_pem,
        client_cert_pem,
        client_key_pem,
        client_fingerprint,
        client_cert_der,
        ca_cert_der,
    }
}

pub(crate) fn write_pem(contents: &str) -> NamedTempFile {
    let mut file = NamedTempFile::new().expect("create temp file");
    file.write_all(contents.as_bytes()).expect("write PEM");
    file
}

pub(crate) fn path(file: &NamedTempFile) -> &str {
    file.path().to_str().expect("temp path is UTF-8")
}
