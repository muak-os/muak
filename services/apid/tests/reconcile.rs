//! TLS HTTP/2 integration tests for reconcile routes through apid.

extern crate alloc;

mod common;
mod fixtures;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::time::Duration;

    use api::error::ApiError;
    use api::log::Entries;
    use api::route::Method;
    use api_http::body::Body;
    use api_http::client::Client;
    use apid::constants::{Backend, SocketPaths};
    use apid::proxy::BackendPool;
    use config::auth::{State, User};
    use config::permission::Permission;
    use http_body_util::BodyExt as _;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use tls_client::client::Connector;
    use tls_server::server::Acceptor;
    use tokio::net::TcpListener;
    use tokio::task::JoinHandle;

    use crate::common::{self, Material};
    use crate::fixtures::mock_backend::MockBackend;

    const ALPN_H2: &[u8] = b"h2";
    const ALPN: &[&[u8]] = &[ALPN_H2];
    const TIMEOUT: Duration = Duration::from_secs(2);
    const LIST_QUERY: &str = "limit=100&columns=1&continue=tok";

    async fn serve_tls(
        listener: TcpListener,
        acceptor: Acceptor,
        pool: Arc<BackendPool>,
        auth: Option<State>,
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
        auth: Option<State>,
    ) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let handle = tokio::spawn(serve_tls(listener, acceptor, pool, auth));

        (addr, handle)
    }

    async fn connect_client(connector: Connector) -> Client {
        let stream = connector.connect().await.expect("TLS connect");

        api_http::client::handshake(stream, TIMEOUT)
            .await
            .expect("HTTP/2 handshake")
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

        connect_client(connector).await
    }

    fn auth_state(material: &Material) -> State {
        State {
            users: vec![User {
                fingerprint: material.client_fingerprint.clone(),
                permissions: vec![Permission::SystemRead],
            }],
            revoked: Vec::new(),
        }
    }

    fn reconcile_pool(backend: &MockBackend) -> Arc<BackendPool> {
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let sockets = SocketPaths::default().with_socket(Backend::Reconciled, socket_path);

        Arc::new(BackendPool::with_sockets(sockets))
    }

    fn reconcile_handler(
        request: Request<Incoming>,
    ) -> core::future::Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let expected = parts.method.as_str() == "GET"
            && parts.uri.path() == "/apis/network.muak.dev/v1alpha1/links"
            && parts.uri.query() == Some(LIST_QUERY);
        if !expected {
            return core::future::ready(Err(ApiError::invalid_request(
                "unexpected reconcile request",
            )));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Entries { entries: vec![] },
        ))
    }

    #[tokio::test]
    async fn reconcile_list_is_forwarded_through_tls_to_reconciled_backend() {
        // ARRANGE
        let backend = MockBackend::start(reconcile_handler).expect("mock backend");
        let pool = reconcile_pool(&backend);
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) = start_server(acceptor, pool, Some(auth_state(&material))).await;
        let mut client = mtls_client(&addr, &material).await;
        let path = format!("/apis/network.muak.dev/v1alpha1/links?{LIST_QUERY}");
        let request = api_http::client::empty_request(Method::Get, &path).expect("request");

        // ACT
        let response = tokio::time::timeout(TIMEOUT, client.send(request))
            .await
            .expect("request timed out")
            .expect("send reconcile request");
        let status = response.status();
        let body = response
            .into_body()
            .collect()
            .await
            .expect("collect body")
            .to_bytes();

        // ASSERT
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.as_ref(), br#"{"entries":[]}"#);
        assert_eq!(backend.connections(), 1);
        server.abort();
        backend.shutdown().await;
    }
}
