//! Integration tests for TLS config loading, TOFU/pinning, ALPN, mTLS, and errors.

mod common;

#[cfg(test)]
mod tests {
    use std::io;

    use anyhow::Context as _;
    use rustls::client::danger::ServerCertVerifier as _;
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use tempfile::NamedTempFile;
    use tls::client::{self, Connector, Stream as ClientStream};
    use tls::server::{self, Acceptor, Stream as ServerStream};
    use tls::tofu::{State, Verifier};
    use tokio::net::TcpListener;

    use crate::common::{Material, material, path, write_pem};

    async fn bind() -> (TcpListener, String) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        (listener, addr)
    }

    async fn handshake(
        connector: &Connector,
        listener: &TcpListener,
        acceptor: &Acceptor,
    ) -> (anyhow::Result<ClientStream>, anyhow::Result<ServerStream>) {
        let client = connector.connect();
        let server = async {
            let (stream, _peer) = listener.accept().await.context("accept TCP")?;
            acceptor.accept(stream).await
        };
        tokio::join!(client, server)
    }

    fn loaded_acceptor(
        material: &Material,
    ) -> (Acceptor, NamedTempFile, NamedTempFile, NamedTempFile) {
        let ca = write_pem(&material.ca_pem);
        let cert = write_pem(&material.server_cert_pem);
        let key = write_pem(&material.server_key_pem);
        let acceptor = Acceptor::load(path(&ca), path(&cert), path(&key)).expect("load TLS config");
        (acceptor, ca, cert, key)
    }

    #[test]
    fn generates_ephemeral_config() {
        // ARRANGE

        // ACT
        let result = Acceptor::ephemeral();

        // ASSERT
        assert!(
            result.is_ok(),
            "ephemeral config generation failed: {:?}",
            result.err()
        );
    }

    #[test]
    fn loads_config_with_valid_paths() {
        // ARRANGE
        let material = material();
        let ca = write_pem(&material.ca_pem);
        let cert = write_pem(&material.server_cert_pem);
        let key = write_pem(&material.server_key_pem);

        // ACT
        let result = Acceptor::load(path(&ca), path(&cert), path(&key));

        // ASSERT
        assert!(
            result.is_ok(),
            "valid TLS config should load: {:?}",
            result.err()
        );
    }

    #[test]
    fn load_config_with_missing_ca_fails() {
        // ARRANGE
        let ca_path = "/nonexistent/ca.crt";
        let server_cert_path = "/nonexistent/server.crt";
        let server_key_path = "/nonexistent/server.key";

        // ACT
        let result = Acceptor::load(ca_path, server_cert_path, server_key_path);

        // ASSERT
        let Err(error) = result else {
            panic!("missing CA cert should fail");
        };
        assert!(
            error.to_string().contains("CA certificate"),
            "error should mention CA certificate: {error}"
        );
    }

    #[test]
    fn verifier_captures_fingerprint_and_enforces_pin() {
        // ARRANGE
        let material = material();
        let cert_der = CertificateDer::from(material.ca_cert_der.clone());
        let server_name = ServerName::try_from("muak-server").expect("server name");
        let expected = pki::cert::compute_fingerprint_der(&material.ca_cert_der);
        let wrong = "0000000000000000000000000000000000000000000000000000000000000000";
        let mismatch_state = State::default();
        let mismatch = Verifier::new(mismatch_state.clone(), Some(wrong));

        // ACT
        let mismatch_result =
            mismatch.verify_server_cert(&cert_der, &[], &server_name, &[], UnixTime::now());
        let capture_state = State::default();
        let capture = Verifier::new(capture_state.clone(), None);
        let capture_result =
            capture.verify_server_cert(&cert_der, &[], &server_name, &[], UnixTime::now());
        let pinned_state = State::default();
        let pinned = Verifier::new(pinned_state.clone(), Some(&expected));
        let pinned_result =
            pinned.verify_server_cert(&cert_der, &[], &server_name, &[], UnixTime::now());

        // ASSERT
        assert!(mismatch_result.is_err(), "pinned mismatch must fail");
        assert!(
            mismatch_state.fingerprint().is_none(),
            "mismatch must not capture"
        );
        assert!(capture_result.is_ok(), "TOFU capture should succeed");
        assert_eq!(capture_state.fingerprint(), Some(expected.as_str()));
        assert!(pinned_result.is_ok(), "matching pin should succeed");
        assert_eq!(pinned_state.fingerprint(), Some(expected.as_str()));
    }

    #[tokio::test]
    async fn tofu_handshake_captures_fingerprint_and_respects_pin() {
        // ARRANGE
        let acceptor = Acceptor::ephemeral().expect("ephemeral acceptor");
        let (listener, addr) = bind().await;
        let state = State::default();
        let connector = Connector::tofu(&addr, state.clone(), None).expect("TOFU connector");

        // ACT
        let (client_result, server_result) = handshake(&connector, &listener, &acceptor).await;
        let fingerprint = state.fingerprint().map(str::to_owned);
        let pinned_connector = Connector::tofu(&addr, State::default(), fingerprint.as_deref())
            .expect("pinned connector");
        let (pinned_client, pinned_server) =
            handshake(&pinned_connector, &listener, &acceptor).await;
        let wrong = "0000000000000000000000000000000000000000000000000000000000000000";
        let mismatch_connector =
            Connector::tofu(&addr, State::default(), Some(wrong)).expect("mismatch connector");
        let (mismatch_client, _mismatch_server) =
            handshake(&mismatch_connector, &listener, &acceptor).await;

        // ASSERT
        let client_stream = client_result.expect("TOFU client handshake");
        let server_stream = server_result.expect("TOFU server handshake");
        assert_eq!(
            client_stream.get_ref().1.alpn_protocol(),
            Some(b"h2".as_slice())
        );
        assert!(server_stream.client_fingerprint().is_none());
        let fingerprint = fingerprint.expect("fingerprint captured");
        assert_eq!(fingerprint.len(), 64);
        assert!(
            pinned_client.is_ok(),
            "matching pin should connect: {:?}",
            pinned_client.err()
        );
        assert!(
            pinned_server.is_ok(),
            "matching pin server failed: {:?}",
            pinned_server.err()
        );
        let mismatch_error = mismatch_client.expect_err("mismatched pin must fail");
        assert!(
            client::is_tls_error(mismatch_error.as_ref()),
            "pin mismatch should classify as TLS error: {mismatch_error:#}"
        );
    }

    #[tokio::test]
    async fn mtls_handshake_exposes_client_certificate_and_alpn() {
        // ARRANGE
        let material = material();
        let (acceptor, _ca, _cert, _key) = loaded_acceptor(&material);
        let (listener, addr) = bind().await;
        let connector = Connector::mtls(
            &addr,
            "muak-server",
            material.ca_pem.as_bytes(),
            material.client_cert_pem.as_bytes(),
            material.client_key_pem.as_bytes(),
        )
        .expect("mTLS connector");

        // ACT
        let (client_result, server_result) = handshake(&connector, &listener, &acceptor).await;

        // ASSERT
        let client_stream = client_result.expect("mTLS client handshake");
        let server_stream = server_result.expect("mTLS server handshake");
        assert_eq!(
            client_stream.get_ref().1.alpn_protocol(),
            Some(b"h2".as_slice())
        );
        assert_eq!(
            server_stream.client_fingerprint(),
            Some(material.client_fingerprint.as_str())
        );
        assert_eq!(
            server_stream.client_certificate(),
            Some(material.client_cert_der.as_slice())
        );
    }

    #[tokio::test]
    async fn loaded_acceptor_allows_unauthenticated_client() {
        // ARRANGE
        let material = material();
        let (acceptor, _ca, _cert, _key) = loaded_acceptor(&material);
        let (listener, addr) = bind().await;
        let connector = Connector::tofu(&addr, State::default(), None).expect("TOFU connector");

        // ACT
        let (client_result, server_result) = handshake(&connector, &listener, &acceptor).await;

        // ASSERT
        let client_stream = client_result.expect("unauthenticated client handshake");
        let server_stream = server_result.expect("server allows unauthenticated client");
        assert_eq!(
            client_stream.get_ref().1.alpn_protocol(),
            Some(b"h2".as_slice())
        );
        assert!(server_stream.client_fingerprint().is_none());
        assert!(server_stream.client_certificate().is_none());
    }

    #[tokio::test]
    async fn network_and_tls_errors_are_classified() {
        // ARRANGE
        let transport_error = anyhow::Error::new(io::Error::new(
            io::ErrorKind::ConnectionRefused,
            "Connection refused",
        ))
        .context("Failed to connect to 127.0.0.1:1");
        let tls_error = anyhow::Error::new(rustls::Error::General(
            "invalid peer certificate".to_owned(),
        ))
        .context("TLS handshake failed with 127.0.0.1:1");
        let closed_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind closed port");
        let closed_addr = closed_listener.local_addr().expect("closed local addr");
        drop(closed_listener);
        let connector =
            Connector::tofu(&closed_addr.to_string(), State::default(), None).expect("connector");

        // ACT
        let actual_transport_error = connector
            .connect()
            .await
            .expect_err("closed port must fail");

        // ASSERT
        assert!(!client::is_tls_error(transport_error.as_ref()));
        assert!(client::is_tls_error(tls_error.as_ref()));
        assert!(!server::is_tls_error(transport_error.as_ref()));
        assert!(server::is_tls_error(tls_error.as_ref()));
        assert!(
            !client::is_tls_error(actual_transport_error.as_ref()),
            "connection refused should be a transport error: {actual_transport_error:#}"
        );
    }
}
