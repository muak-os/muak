//! TLS HTTP/2 integration tests for the legacy VM gRPC proxy slice.

extern crate alloc;

mod common;
mod fixtures;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::time::Duration;

    use api::error::ApiError;
    use api::route::Method;
    use api_http::{Body, Client, client};
    use apid::proxy::BackendPool;
    use config::permission::Permission;
    use hyper::body::Incoming;
    use hyper::header::{CONTENT_TYPE, HeaderValue};
    use hyper::{Request, Response};
    use tls_client::client::Connector;
    use tls_client::tofu;
    use tls_server::server::Acceptor;
    use tokio::net::TcpListener;
    use tokio::task::JoinHandle;
    use tokio::time;

    use crate::common::{self, Material};
    use crate::fixtures::mock_backend::MockBackend;

    const ALPN_H2: &[u8] = b"h2";
    const ALPN: &[&[u8]] = &[ALPN_H2];
    const TIMEOUT: Duration = Duration::from_secs(2);

    async fn serve_tls(
        listener: TcpListener,
        acceptor: Acceptor,
        pool: Arc<BackendPool>,
        auth: Option<config::auth::State>,
    ) {
        apid::run_with_pool(
            &listener,
            &acceptor,
            core::future::pending::<()>(),
            false,
            pool,
            auth,
        )
        .await;
    }

    async fn start_server(
        acceptor: Acceptor,
        pool: Arc<BackendPool>,
        auth: Option<config::auth::State>,
    ) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let handle = tokio::spawn(serve_tls(listener, acceptor, pool, auth));

        (addr, handle)
    }

    async fn mtls_client(addr: &str, material: &Material) -> Client {
        let connector = Connector::mtls(
            addr,
            "muak-server",
            material.ca_pem.as_bytes(),
            material.client_cert_pem.as_bytes(),
            material.client_key_pem.as_bytes(),
            ALPN,
        )
        .expect("mTLS connector");
        let stream = connector.connect().await.expect("TLS connect");

        client::handshake(stream, TIMEOUT)
            .await
            .expect("HTTP/2 handshake")
    }

    async fn anonymous_client(addr: &str) -> Client {
        let connector =
            Connector::tofu(addr, tofu::State::default(), None, ALPN).expect("TOFU connector");
        let stream = connector.connect().await.expect("TLS connect");

        client::handshake(stream, TIMEOUT)
            .await
            .expect("HTTP/2 handshake")
    }

    fn admin_auth(material: &Material) -> config::auth::State {
        config::auth::State {
            users: vec![config::auth::User {
                fingerprint: material.client_fingerprint.clone(),
                permissions: vec![Permission::Admin],
            }],
            revoked: Vec::new(),
        }
    }

    fn grpc_backend() -> Response<Body> {
        let mut response =
            Response::new(Body::Full(hyper::body::Bytes::from_static(b"grpc-vm-ok")));
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("application/grpc"));
        response
            .headers_mut()
            .insert("grpc-status", HeaderValue::from_static("0"));

        response
    }

    async fn grpc_handler(_request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        Ok(grpc_backend())
    }

    fn grpc_request() -> Request<Body> {
        client::raw_request(
            Method::Post,
            "/muak.vm.v1.VmService/CreateVm",
            "application/grpc",
            Body::Empty,
        )
        .expect("grpc request")
    }

    fn grpc_status(response: &Response<Incoming>) -> Option<&str> {
        response
            .headers()
            .get("grpc-status")
            .and_then(|value| value.to_str().ok())
    }

    #[tokio::test]
    async fn authorized_legacy_vm_grpc_request_proxies_through_tls_to_backend() {
        // ARRANGE
        let backend = MockBackend::start(grpc_handler).expect("mock backend");
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let pool = Arc::new(BackendPool::with_workloadd_socket(socket_path));
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) = start_server(acceptor, pool, Some(admin_auth(&material))).await;
        let mut client = mtls_client(&addr, &material).await;

        // ACT
        let response = time::timeout(TIMEOUT, client.send(grpc_request()))
            .await
            .expect("send timed out")
            .expect("grpc proxy request");
        let status = response.status();
        let header_status = grpc_status(&response).map(str::to_owned);
        let body = http_body_util::BodyExt::collect(response.into_body())
            .await
            .expect("collect body")
            .to_bytes();

        // ASSERT
        assert_eq!(status.as_u16(), 200);
        assert_eq!(header_status.as_deref(), Some("0"));
        assert_eq!(body.as_ref(), b"grpc-vm-ok");
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn anonymous_legacy_vm_grpc_request_is_unauthenticated() {
        // ARRANGE
        let backend = MockBackend::start(grpc_handler).expect("mock backend");
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let pool = Arc::new(BackendPool::with_workloadd_socket(socket_path));
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) = start_server(acceptor, pool, Some(admin_auth(&material))).await;
        let mut client = anonymous_client(&addr).await;

        // ACT
        let response = time::timeout(TIMEOUT, client.send(grpc_request()))
            .await
            .expect("send timed out")
            .expect("grpc proxy request");

        // ASSERT
        assert_eq!(grpc_status(&response), Some("16"));
        assert_eq!(backend.connections(), 0);
        server.abort();
        backend.shutdown().await;
    }
}
