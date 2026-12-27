//! Shared TLS fixtures for apid integration tests.

#![cfg(test)]

use std::io::Write as _;

use tempfile::NamedTempFile;
use tls_server::server::Acceptor;

const ALPN_H2: &[u8] = b"h2";
const ALPN: &[&[u8]] = &[ALPN_H2];

pub(crate) struct Material {
    pub(crate) ca_pem: String,
    pub(crate) server_cert_pem: String,
    pub(crate) server_key_pem: String,
    pub(crate) client_cert_pem: String,
    pub(crate) client_key_pem: String,
    pub(crate) client_fingerprint: String,
}

pub(crate) struct ServerFiles {
    _ca: NamedTempFile,
    _cert: NamedTempFile,
    _key: NamedTempFile,
}

pub(crate) fn material() -> Material {
    let (ca_signer, ca_cert) = pki::cert::generate_ca("Test CA", "Muak").expect("generate CA");
    let ca_pem = pki::pem::encode_cert(&ca_cert).expect("encode CA cert");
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

pub(crate) fn loaded_acceptor(material: &Material) -> (Acceptor, ServerFiles) {
    let ca = write_pem(&material.ca_pem);
    let cert = write_pem(&material.server_cert_pem);
    let key = write_pem(&material.server_key_pem);
    let acceptor =
        Acceptor::load(path(&ca), path(&cert), path(&key), ALPN).expect("load test TLS config");

    (
        acceptor,
        ServerFiles {
            _ca: ca,
            _cert: cert,
            _key: key,
        },
    )
}
