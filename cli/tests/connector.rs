//! Integration tests for the CLI TLS connector.

pub mod common;

#[cfg(test)]
mod tests {
    use core::convert::Infallible;
    use std::net::TcpListener as StdTcpListener;

    use config::user::ServerContext;
    use hyper::body::Incoming;
    use hyper::server::conn::http2 as server_http2;
    use hyper::{Request, Response};
    use hyper_util::rt::{TokioExecutor, TokioIo};
    use muakctl::client::auth_service::ListPendingCsrsRequest;
    use muakctl::client::auth_service::auth_service_client::AuthServiceClient;
    use muakctl::client::connector::{
        connect, connect_http, connect_http_insecure, connect_http_pinned, connect_tls_insecure,
        connect_tls_pinned,
    };
    use tls_server::server::{Acceptor, Stream};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::task::JoinHandle;
    use tonic::body::Body;
    use tonic::{Code, Request as TonicRequest};

    use crate::common::{loaded_acceptor, material};

    async fn serve_stream(stream: Stream) {
        let service = hyper::service::service_fn(|_req: Request<Incoming>| async {
            Ok::<_, Infallible>(
                Response::builder()
                    .status(200)
                    .header("content-type", "application/grpc")
                    .header("grpc-status", "12")
                    .header("grpc-message", "Unimplemented")
                    .body(Body::empty())
                    .expect("build gRPC response"),
            )
        });
        let io = TokioIo::new(stream);
        let _serve = server_http2::Builder::new(TokioExecutor::new())
            .serve_connection(io, service)
            .await;
    }

    async fn serve_connection(acceptor: Acceptor, stream: TcpStream) {
        if let Ok(tls_stream) = acceptor.accept(stream).await {
            serve_stream(tls_stream).await;
        }
    }

    async fn accept_loop(listener: TcpListener, acceptor: Acceptor) {
        while let Ok((stream, _peer)) = listener.accept().await {
            let acceptor = acceptor.clone();
            let _task = tokio::spawn(serve_connection(acceptor, stream));
        }
    }

    async fn spawn_server(acceptor: Acceptor) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let handle = tokio::spawn(accept_loop(listener, acceptor));

        (addr, handle)
    }

    async fn accept_mtls_connection(listener: TcpListener, acceptor: Acceptor) -> Option<String> {
        let Ok((stream, _peer)) = listener.accept().await else {
            return None;
        };
        let Ok(tls_stream) = acceptor.accept(stream).await else {
            return None;
        };
        let fingerprint = tls_stream.client_fingerprint().map(str::to_owned);
        let _serve = tokio::spawn(serve_stream(tls_stream));

        fingerprint
    }

    async fn spawn_mtls_server(acceptor: Acceptor) -> (String, JoinHandle<Option<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let handle = tokio::spawn(accept_mtls_connection(listener, acceptor));

        (addr, handle)
    }

    #[tokio::test]
    async fn http_mtls_connector_returns_ready_client() {
        // ARRANGE
        let material = material();
        let (acceptor, _ca, _cert, _key) = loaded_acceptor(&material);
        let (addr, server) = spawn_mtls_server(acceptor).await;
        let ctx = ServerContext::from_pem(
            &addr,
            &material.ca_pem,
            &material.client_cert_pem,
            material.client_key_pem.as_bytes(),
        );

        // ACT
        let client = connect_http(&ctx).await.expect("mTLS HTTP/2 connect");
        let fingerprint = server.await.expect("server task");

        // ASSERT
        assert!(client.is_ready());
        assert_eq!(
            fingerprint.as_deref(),
            Some(material.client_fingerprint.as_str())
        );
    }

    #[tokio::test]
    async fn http_tofu_connector_returns_fingerprint_and_enforces_pin() {
        // ARRANGE
        let material = material();
        let (acceptor, _ca, _cert, _key) = loaded_acceptor(&material);
        let (addr, server) = spawn_server(acceptor).await;
        let wrong = "0000000000000000000000000000000000000000000000000000000000000000";

        // ACT
        let (client, fingerprint) = connect_http_insecure(&addr)
            .await
            .expect("TOFU HTTP/2 connect");
        let pinned = connect_http_pinned(&addr, &fingerprint).await;
        let mismatch = connect_http_pinned(&addr, wrong).await;

        // ASSERT
        assert!(client.is_ready());
        assert_eq!(fingerprint.len(), 64);
        assert!(pinned.is_ok(), "matching pin should connect");
        let error = mismatch.err().expect("mismatched pin must fail");
        assert!(
            format!("{error:#}").contains("TLS handshake failed"),
            "pin mismatch should map to TLS failure: {error:#}"
        );
        server.abort();
    }

    #[tokio::test]
    async fn mtls_connector_exposes_channel_and_server_sees_fingerprint() {
        // ARRANGE
        let material = material();
        let (acceptor, _ca, _cert, _key) = loaded_acceptor(&material);
        let (addr, server) = spawn_mtls_server(acceptor).await;
        let ctx = ServerContext::from_pem(
            &addr,
            &material.ca_pem,
            &material.client_cert_pem,
            material.client_key_pem.as_bytes(),
        );

        // ACT
        let result = connect(&ctx, 5).await;

        // ASSERT
        let channel = result.expect("mTLS connect should succeed");
        let fingerprint = server.await.expect("server task");
        assert_eq!(
            fingerprint.as_deref(),
            Some(material.client_fingerprint.as_str())
        );
        let mut client = AuthServiceClient::new(channel);
        let status = client
            .list_pending_csrs(TonicRequest::new(ListPendingCsrsRequest {}))
            .await
            .expect_err("mock server returns unimplemented");
        assert_eq!(status.code(), Code::Unimplemented);
    }

    #[tokio::test]
    async fn tofu_connector_returns_fingerprint_and_enforces_pin() {
        // ARRANGE
        let material = material();
        let (acceptor, _ca, _cert, _key) = loaded_acceptor(&material);
        let (addr, server) = spawn_server(acceptor).await;
        let wrong = "0000000000000000000000000000000000000000000000000000000000000000";

        // ACT
        let (channel, fingerprint) = connect_tls_insecure(&addr, 5)
            .await
            .expect("TOFU connect should succeed");
        let pinned = connect_tls_pinned(&addr, 5, &fingerprint).await;
        drop(channel);
        let mismatch_result = connect_tls_pinned(&addr, 5, wrong).await;

        // ASSERT
        assert_eq!(fingerprint.len(), 64);
        assert!(
            fingerprint
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase()),
            "fingerprint should be lowercase hex: {fingerprint}"
        );
        assert!(
            pinned.is_ok(),
            "matching pin should connect: {:?}",
            pinned.err()
        );
        let mismatch = mismatch_result.expect_err("mismatched pin must fail");
        assert!(
            format!("{mismatch:#}").contains("(TLS pinned)"),
            "pin error should keep its context: {mismatch:#}"
        );
        server.abort();
    }

    #[tokio::test]
    async fn mtls_connect_classifies_tls_failure() {
        // ARRANGE
        let server_material = material();
        let (acceptor, _ca, _cert, _key) = loaded_acceptor(&server_material);
        let (addr, server) = spawn_server(acceptor).await;
        let client_material = material();
        let ctx = ServerContext::from_pem(
            &addr,
            &client_material.ca_pem,
            &client_material.client_cert_pem,
            client_material.client_key_pem.as_bytes(),
        );

        // ACT
        let result = connect(&ctx, 5).await;

        // ASSERT
        let error = result.expect_err("untrusted server certificate must fail");
        let message = format!("{error:#}");
        assert!(
            message.contains("TLS handshake failed with"),
            "TLS failure should use the TLS message: {message}"
        );
        assert!(
            message.contains("use --insecure"),
            "TLS failure should hint --insecure: {message}"
        );
        server.abort();
    }

    #[tokio::test]
    async fn mtls_connect_classifies_transport_failure() {
        // ARRANGE
        let listener = StdTcpListener::bind("127.0.0.1:0").expect("bind closed port");
        let addr = listener
            .local_addr()
            .expect("closed local addr")
            .to_string();
        drop(listener);
        let material = material();
        let ctx = ServerContext::from_pem(
            &addr,
            &material.ca_pem,
            &material.client_cert_pem,
            material.client_key_pem.as_bytes(),
        );

        // ACT
        let result = connect(&ctx, 5).await;

        // ASSERT
        let error = result.expect_err("closed port must fail");
        let message = format!("{error:#}");
        assert!(
            message.contains("Failed to connect to"),
            "transport failure should use the connect message: {message}"
        );
        assert!(
            !message.contains("TLS handshake failed"),
            "transport failure must not be classified as TLS: {message}"
        );
    }
}
