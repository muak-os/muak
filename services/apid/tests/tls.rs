//! Integration tests for apid TLS configuration and gRPC transport.

mod common;

#[cfg(test)]
mod tests {
    use core::future;

    use http_body_util::Empty;
    use hyper::Request;
    use hyper::body::Bytes;
    use hyper::client::conn::http2;
    use hyper_util::rt::{TokioExecutor, TokioIo};
    use tls_client::client::{Connector, Stream};
    use tls_client::tofu::State;
    use tls_server::server::Acceptor;
    use tokio::net::TcpListener;

    use crate::common;

    const PROTECTED_PATH: &str = "/muak.auth.v1.AuthService/ListPendingCsrs";
    const ALPN_H2: &[u8] = b"h2";
    const ALPN: &[&[u8]] = &[ALPN_H2];

    async fn accept_fingerprint(listener: TcpListener, acceptor: Acceptor) -> Option<String> {
        let (stream, _peer) = listener.accept().await.ok()?;
        let tls_stream = acceptor.accept(stream).await.ok()?;

        tls_stream.client_fingerprint().map(str::to_owned)
    }

    fn mtls_connector(addr: &str, material: &common::Material) -> Connector {
        Connector::mtls(
            addr,
            "muak-server",
            material.ca_pem.as_bytes(),
            material.client_cert_pem.as_bytes(),
            material.client_key_pem.as_bytes(),
            ALPN,
        )
        .expect("mTLS client connector")
    }

    async fn serve(listener: TcpListener, acceptor: Acceptor) {
        apid::run(&listener, &acceptor, future::pending::<()>(), false).await;
    }

    async fn grpc_status(stream: Stream, path: &str) -> String {
        assert_eq!(stream.get_ref().1.alpn_protocol(), Some(b"h2".as_slice()));
        let io = TokioIo::new(stream);
        let (mut sender, connection) = http2::handshake(TokioExecutor::new(), io)
            .await
            .expect("HTTP/2 client handshake");
        let connection_task = tokio::spawn(async move {
            let _connection = connection.await;
        });
        let request = Request::builder()
            .method("POST")
            .uri(format!("http://localhost{path}"))
            .header("content-type", "application/grpc")
            .body(Empty::<Bytes>::new())
            .expect("build gRPC request");
        let response = sender
            .send_request(request)
            .await
            .expect("send gRPC request");
        assert_eq!(response.status(), 200);
        assert_eq!(
            response
                .headers()
                .get("content-type")
                .and_then(|value| value.to_str().ok()),
            Some("application/grpc")
        );
        let status = response
            .headers()
            .get("grpc-status")
            .and_then(|value| value.to_str().ok())
            .expect("grpc-status header")
            .to_owned();
        connection_task.abort();

        status
    }

    #[tokio::test]
    async fn ephemeral_setup_serves_grpc_over_tls() {
        // ARRANGE
        let acceptor = apid::setup_tls(true).expect("generate ephemeral TLS config");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let server = tokio::spawn(serve(listener, acceptor));
        let connector =
            Connector::tofu(&addr, State::default(), None, ALPN).expect("TOFU client connector");

        // ACT
        let stream = connector.connect().await.expect("TLS connect");
        let status = grpc_status(stream, PROTECTED_PATH).await;

        // ASSERT
        assert_eq!(status, "16");
        server.abort();
    }

    #[tokio::test]
    async fn loaded_certs_extract_client_fingerprint() {
        // ARRANGE
        let material = common::material();
        let (acceptor, _server_files) = common::loaded_acceptor(&material);
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let server = tokio::spawn(serve(listener, acceptor.clone()));
        let probe_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind probe listener");
        let probe_addr = probe_listener
            .local_addr()
            .expect("probe local addr")
            .to_string();
        let probe_acceptor = acceptor.clone();
        let probe = tokio::spawn(accept_fingerprint(probe_listener, probe_acceptor));
        let probe_connector = mtls_connector(&probe_addr, &material);
        let mtls = mtls_connector(&addr, &material);
        let anonymous =
            Connector::tofu(&addr, State::default(), None, ALPN).expect("TOFU client connector");

        // ACT
        let probe_stream = probe_connector.connect().await.expect("probe mTLS connect");
        let probe_fingerprint = probe.await.expect("probe task");
        drop(probe_stream);
        let authenticated_stream = mtls.connect().await.expect("mTLS connect");
        let authenticated_status = grpc_status(authenticated_stream, PROTECTED_PATH).await;
        let anonymous_stream = anonymous.connect().await.expect("anonymous connect");
        let anonymous_status = grpc_status(anonymous_stream, PROTECTED_PATH).await;

        // ASSERT
        assert_eq!(
            probe_fingerprint.as_deref(),
            Some(material.client_fingerprint.as_str())
        );
        assert_eq!(authenticated_status, "7");
        assert_eq!(anonymous_status, "16");
        server.abort();
    }
}
