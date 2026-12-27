//! Shared TLS fixtures for server integration tests.

#![cfg(test)]

use std::io::Write as _;

use tempfile::NamedTempFile;

pub(crate) struct Material {
    pub(crate) ca: String,
    pub(crate) cert: String,
    pub(crate) key: String,
}

pub(crate) fn material() -> Material {
    let (ca_signer, ca_cert) = pki::cert::generate_ca("Test CA", "Test").expect("generate CA");
    let ca_pem = pki::pem::encode_cert(&ca_cert).expect("encode CA cert");

    let (server_signer, server_cert) =
        pki::cert::generate_server("test-server", "Test", &ca_signer, &ca_cert)
            .expect("generate server cert");
    let server_cert_pem = pki::pem::encode_cert(&server_cert).expect("encode server cert");
    let server_key_pem =
        pki::pem::encode_pkcs8(server_signer.pkcs8_der()).expect("encode server key");

    Material {
        ca: ca_pem,
        cert: server_cert_pem,
        key: server_key_pem,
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
