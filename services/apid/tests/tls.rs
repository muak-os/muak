//! Integration tests for apid TLS configuration and HTTP/2 JSON transport.

extern crate alloc;

mod common;
mod fixtures;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::future::Ready;
    use core::time::Duration;

    use api::error::{ApiError, Code};
    use api::route::Method;
    use api::vm::List;
    use api_http::body::Body;
    use api_http::client::Client;
    use apid::constants::{Backend, SocketPaths};
    use apid::proxy::BackendPool;
    use config::auth::{State, User};
    use config::permission::Permission;
    use hyper::body::Incoming;
    use hyper::header::HeaderValue;
    use hyper::{Request, Response, StatusCode};
    use tls_client::client::{Connector, Stream};
    use tls_client::tofu::State as TofuState;
    use tls_server::server::Acceptor;
    use tokio::net::TcpListener;

    use crate::common::{self, Material};
    use crate::fixtures::mock_backend::MockBackend;

    const ALPN_H2: &[u8] = b"h2";
    const ALPN: &[&[u8]] = &[ALPN_H2];
    const TIMEOUT: Duration = Duration::from_secs(2);

    async fn accept_fingerprint(listener: TcpListener, acceptor: Acceptor) -> Option<String> {
        let (stream, _peer) = listener.accept().await.ok()?;
        let tls_stream = acceptor.accept(stream).await.ok()?;

        tls_stream.client_fingerprint().map(str::to_owned)
    }

    fn mtls_connector(addr: &str, material: &Material) -> Connector {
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

    async fn serve(
        listener: TcpListener,
        acceptor: Acceptor,
        maintenance_mode: bool,
        pool: Arc<BackendPool>,
        auth: Option<State>,
    ) {
        apid::run_with_pool(
            &listener,
            &acceptor,
            core::future::pending::<()>(),
            maintenance_mode,
            pool,
            auth,
        )
        .await;
    }

    fn header_echo_backend(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let shared = parts
            .headers
            .get(api_http::CLIENT_FINGERPRINT)
            .cloned()
            .unwrap_or_else(|| HeaderValue::from_static("none"));
        let shared_count = parts
            .headers
            .get_all(api_http::CLIENT_FINGERPRINT)
            .iter()
            .count();
        let mut response = Response::new(Body::Empty);
        let headers = response.headers_mut();
        headers.insert("x-backend-shared", shared);
        headers.insert(
            "x-backend-shared-count",
            HeaderValue::from_str(&shared_count.to_string()).expect("count header"),
        );

        core::future::ready(Ok(response))
    }

    async fn handshake_over_tls(stream: Stream) -> Client {
        assert_eq!(stream.get_ref().1.alpn_protocol(), Some(b"h2".as_slice()));

        api_http::client::handshake(stream, TIMEOUT)
            .await
            .expect("HTTP/2 handshake")
    }

    #[tokio::test]
    async fn ephemeral_setup_serves_json_over_tls() {
        // ARRANGE
        let acceptor = apid::setup_tls(true).expect("generate ephemeral TLS config");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let server = tokio::spawn(serve(
            listener,
            acceptor,
            false,
            Arc::new(BackendPool::new()),
            None,
        ));
        let connector = Connector::tofu(&addr, TofuState::default(), None, ALPN)
            .expect("TOFU client connector");
        let request = api_http::client::empty_request(Method::Get, "/v1/vms").expect("vms request");

        // ACT
        let stream = connector.connect().await.expect("TLS connect");
        let mut client = handshake_over_tls(stream).await;
        let error = client
            .call::<List>(request, TIMEOUT)
            .await
            .expect_err("anonymous request must be unauthenticated");

        // ASSERT
        assert_eq!(error.code(), Code::Unauthenticated);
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
        let dir = tempfile::tempdir().expect("temp dir");
        let missing_socket = dir.path().join("missing-workloadd.sock");
        let sockets = SocketPaths::default().with_socket(
            Backend::Workloadd,
            missing_socket.to_str().expect("socket path"),
        );
        let pool = Arc::new(BackendPool::with_sockets(sockets));
        let auth = State {
            users: vec![User {
                fingerprint: material.client_fingerprint.clone(),
                permissions: vec![Permission::VmRead],
            }],
            revoked: Vec::new(),
        };
        let server = tokio::spawn(serve(listener, acceptor.clone(), false, pool, Some(auth)));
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
        let anonymous = Connector::tofu(&addr, TofuState::default(), None, ALPN)
            .expect("TOFU client connector");
        let authenticated_request =
            api_http::client::empty_request(Method::Get, "/v1/vms").expect("vms request");
        let anonymous_request =
            api_http::client::empty_request(Method::Get, "/v1/vms").expect("vms request");

        // ACT
        let probe_stream = probe_connector.connect().await.expect("probe mTLS connect");
        let probe_fingerprint = probe.await.expect("probe task");
        drop(probe_stream);
        let authenticated_stream = mtls.connect().await.expect("mTLS connect");
        let mut authenticated_client = handshake_over_tls(authenticated_stream).await;
        let authenticated_status = authenticated_client
            .call::<List>(authenticated_request, TIMEOUT)
            .await
            .expect_err("missing backend must be unavailable")
            .code();
        let anonymous_stream = anonymous.connect().await.expect("anonymous connect");
        let mut anonymous_client = handshake_over_tls(anonymous_stream).await;
        let anonymous_status = anonymous_client
            .call::<List>(anonymous_request, TIMEOUT)
            .await
            .expect_err("anonymous request must be unauthenticated")
            .code();

        // ASSERT
        assert_eq!(
            probe_fingerprint.as_deref(),
            Some(material.client_fingerprint.as_str())
        );
        assert_eq!(authenticated_status, Code::Unavailable);
        assert_eq!(anonymous_status, Code::Unauthenticated);
        server.abort();
    }

    #[tokio::test]
    async fn gateway_forwards_authenticated_fingerprint_and_ignores_spoofed_headers() {
        // ARRANGE
        let backend = MockBackend::start(header_echo_backend).expect("mock backend");
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let sockets = SocketPaths::default().with_socket(Backend::Workloadd, socket_path);
        let pool = Arc::new(BackendPool::with_sockets(sockets));
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let auth = State {
            users: vec![User {
                fingerprint: material.client_fingerprint.clone(),
                permissions: vec![Permission::VmRead],
            }],
            revoked: Vec::new(),
        };
        let server = tokio::spawn(serve(listener, acceptor, false, pool, Some(auth)));
        let connector = mtls_connector(&addr, &material);
        let stream = connector.connect().await.expect("mTLS connect");
        let mut client = handshake_over_tls(stream).await;
        let mut request =
            api_http::client::empty_request(Method::Get, "/v1/vms").expect("vms request");
        request.headers_mut().append(
            api_http::CLIENT_FINGERPRINT,
            HeaderValue::from_static("spoofed"),
        );
        request.headers_mut().append(
            api_http::CLIENT_FINGERPRINT,
            HeaderValue::from_static("spoofed-again"),
        );

        // ACT
        let response = tokio::time::timeout(TIMEOUT, client.send(request))
            .await
            .expect("send timed out")
            .expect("proxy response");

        // ASSERT
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get("x-backend-shared")
                .and_then(|value| value.to_str().ok()),
            Some(material.client_fingerprint.as_str())
        );
        assert_eq!(
            response
                .headers()
                .get("x-backend-shared-count")
                .and_then(|value| value.to_str().ok()),
            Some("1")
        );
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn gateway_allows_maintenance_route_with_injected_auth_state() {
        // ARRANGE
        let backend = MockBackend::start(header_echo_backend).expect("mock backend");
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let sockets = SocketPaths::default().with_socket(Backend::Granola, socket_path);
        let pool = Arc::new(BackendPool::with_sockets(sockets));
        let acceptor = apid::setup_tls(true).expect("ephemeral TLS config");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let server = tokio::spawn(serve(
            listener,
            acceptor,
            true,
            pool,
            Some(State::default()),
        ));
        let connector = Connector::tofu(&addr, TofuState::default(), None, ALPN)
            .expect("TOFU client connector");
        let stream = connector.connect().await.expect("TLS connect");
        let mut client = handshake_over_tls(stream).await;
        let request =
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("logs request");

        // ACT
        let response = tokio::time::timeout(TIMEOUT, client.send(request))
            .await
            .expect("send timed out")
            .expect("proxy response");

        // ASSERT
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get("x-backend-shared")
                .and_then(|value| value.to_str().ok()),
            Some("none")
        );
        assert_eq!(
            response
                .headers()
                .get("x-backend-shared-count")
                .and_then(|value| value.to_str().ok()),
            Some("0")
        );
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn gateway_forwards_no_identity_header_without_client_certificate() {
        // ARRANGE
        let backend = MockBackend::start(header_echo_backend).expect("mock backend");
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let sockets = SocketPaths::default().with_socket(Backend::Provisiond, socket_path);
        let pool = Arc::new(BackendPool::with_sockets(sockets));
        let acceptor = apid::setup_tls(true).expect("ephemeral TLS config");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let server = tokio::spawn(serve(listener, acceptor, true, pool, None));
        let connector = Connector::tofu(&addr, TofuState::default(), None, ALPN)
            .expect("TOFU client connector");
        let stream = connector.connect().await.expect("TLS connect");
        let mut client = handshake_over_tls(stream).await;
        let mut request =
            api_http::client::empty_request(Method::Get, "/v1/version").expect("version request");
        request.headers_mut().append(
            api_http::CLIENT_FINGERPRINT,
            HeaderValue::from_static("spoofed"),
        );

        // ACT
        let response = tokio::time::timeout(TIMEOUT, client.send(request))
            .await
            .expect("send timed out")
            .expect("proxy response");

        // ASSERT
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get("x-backend-shared")
                .and_then(|value| value.to_str().ok()),
            Some("none")
        );
        assert_eq!(
            response
                .headers()
                .get("x-backend-shared-count")
                .and_then(|value| value.to_str().ok()),
            Some("0")
        );
        server.abort();
        backend.shutdown().await;
    }
}
