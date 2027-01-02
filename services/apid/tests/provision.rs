//! TLS HTTP/2 integration tests for provision, auth, power, security, and version routes.

extern crate alloc;

mod common;
mod fixtures;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::future::Ready;
    use core::time::Duration;

    use api::error::{ApiError, Code};
    use api::provision::install::Event;
    use api::route;
    use api::route::{ALL, Method, Route, Service};
    use api::version::Info;
    use api_http::body::Body;
    use api_http::client::Client;
    use apid::constants::{Backend, SocketPaths};
    use apid::proxy::BackendPool;
    use config::auth::{State, User};
    use config::permission::Permission;
    use http_body_util::BodyExt;
    use hyper::body::{Bytes, Incoming};
    use hyper::{Request, Response, StatusCode};
    use tls_client::client::Connector;
    use tls_client::tofu::State as TofuState;
    use tls_server::server::Acceptor;
    use tokio::net::TcpListener;
    use tokio::sync::mpsc;
    use tokio::task::{JoinHandle, JoinSet};

    use crate::common::{self, Material};
    use crate::fixtures::mock_backend::MockBackend;

    const ALPN_H2: &[u8] = b"h2";
    const ALPN: &[&[u8]] = &[ALPN_H2];
    const TIMEOUT: Duration = Duration::from_secs(2);
    const INSTALL_LINE_ONE: &[u8] = b"{\"type\":\"message\",\"message\":\"installing\"}\n";
    const INSTALL_LINE_TWO: &[u8] =
        b"{\"type\":\"completed\",\"ca_pem\":\"ca\",\"client_cert_pem\":\"cert\",\"server_name\":\"muak\"}\n";

    async fn serve_tls(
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

    async fn start_server(
        acceptor: Acceptor,
        maintenance_mode: bool,
        pool: Arc<BackendPool>,
        auth: Option<State>,
    ) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let handle = tokio::spawn(serve_tls(listener, acceptor, maintenance_mode, pool, auth));

        (addr, handle)
    }

    async fn connect_client(connector: Connector) -> Client {
        let stream = connector.connect().await.expect("TLS connect");

        api_http::client::handshake(stream, TIMEOUT)
            .await
            .expect("HTTP/2 handshake")
    }

    async fn http_client(addr: &str) -> Client {
        let connector =
            Connector::tofu(addr, TofuState::default(), None, ALPN).expect("TOFU connector");

        connect_client(connector).await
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

    fn admin_auth(material: &Material) -> State {
        State {
            users: vec![User {
                fingerprint: material.client_fingerprint.clone(),
                permissions: vec![Permission::Admin],
            }],
            revoked: Vec::new(),
        }
    }

    fn concrete_segment(segment: &str) -> &str {
        if route::placeholder(segment).is_some() {
            "sample"
        } else {
            segment
        }
    }

    fn concrete_path(pattern: &str) -> String {
        pattern
            .split('/')
            .map(concrete_segment)
            .collect::<Vec<_>>()
            .join("/")
    }

    fn provision_slice_routes() -> Vec<&'static Route> {
        ALL.iter()
            .filter(|route| {
                matches!(
                    route.service,
                    Service::Provision | Service::Security | Service::Version
                )
            })
            .collect()
    }

    fn auth_routes() -> Vec<&'static Route> {
        ALL.iter()
            .filter(|route| route.service == Service::Auth)
            .collect()
    }

    fn power_routes() -> Vec<&'static Route> {
        ALL.iter()
            .filter(|route| route.service == Service::Power)
            .collect()
    }

    fn echo_backend(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let out = format!(
            "{} {}{}",
            parts.method.as_str(),
            parts.uri.path(),
            parts
                .uri
                .query()
                .map_or_else(String::new, |query| format!("?{query}"))
        );

        core::future::ready(Ok(Response::new(Body::Full(Bytes::from(out)))))
    }

    fn version_backend(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.method.as_str() != "GET" || parts.uri.path() != "/v1/version" {
            return core::future::ready(Err(ApiError::invalid_request(
                "unexpected version request",
            )));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Info {
                version: "v1.2.3".to_owned(),
            },
        ))
    }

    fn install_backend(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.method.as_str() != "POST" || parts.uri.path() != "/v1/install" {
            return core::future::ready(Err(ApiError::invalid_request(
                "unexpected install request",
            )));
        }
        let (tx, rx) = mpsc::channel(2);
        tokio::spawn(async move {
            let _first = tx.send(Bytes::from_static(INSTALL_LINE_ONE)).await;
            let _second = tx.send(Bytes::from_static(INSTALL_LINE_TWO)).await;
        });

        core::future::ready(Ok(api_http::ndjson::response(rx)))
    }

    async fn fetch_error(
        client: &mut Client,
        method: Method,
        path: &str,
    ) -> (StatusCode, ApiError) {
        let request = api_http::client::empty_request(method, path).expect("build request");
        let response = tokio::time::timeout(TIMEOUT, client.send(request))
            .await
            .expect("send timed out")
            .expect("send request");
        let status = response.status();
        let error = api_http::json::expect::<Info>(response)
            .await
            .expect_err("expected JSON error response");

        (status, error)
    }

    async fn proxy_route(client: &mut Client, route: &Route) -> Option<String> {
        let path = concrete_path(route.pattern);
        let request =
            api_http::client::empty_request(route.method, &path).expect("build route request");
        let response = tokio::time::timeout(TIMEOUT, client.send(request))
            .await
            .expect("send timed out")
            .expect("send route request");
        let status = response.status();
        let body = BodyExt::collect(response.into_body())
            .await
            .expect("collect body")
            .to_bytes();
        let method = match route.method {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Delete => "DELETE",
        };
        let expected = format!("{method} {path}");

        (status != StatusCode::OK || body.as_ref() != expected.as_bytes()).then(|| {
            format!(
                "{method} {path} -> {status} {}",
                String::from_utf8_lossy(&body)
            )
        })
    }

    fn spawn_route_check(
        tasks: &mut JoinSet<Option<String>>,
        client: &Client,
        route: &'static Route,
    ) {
        let mut client = client.clone();
        let _handle = tasks.spawn(async move { proxy_route(&mut client, route).await });
    }

    fn provision_pool(socket_path: &str) -> Arc<BackendPool> {
        let sockets = SocketPaths::default().with_socket(Backend::Provisiond, socket_path);

        Arc::new(BackendPool::with_sockets(sockets))
    }

    fn auth_pool(socket_path: &str) -> Arc<BackendPool> {
        let sockets = SocketPaths::default().with_socket(Backend::Authd, socket_path);

        Arc::new(BackendPool::with_sockets(sockets))
    }

    fn power_pool(socket_path: &str) -> Arc<BackendPool> {
        let sockets = SocketPaths::default().with_socket(Backend::Powerd, socket_path);

        Arc::new(BackendPool::with_sockets(sockets))
    }

    fn spawn_route_checks(client: &Client, routes: &[&'static Route]) -> JoinSet<Option<String>> {
        let mut tasks = JoinSet::new();
        for route in routes {
            spawn_route_check(&mut tasks, client, route);
        }

        tasks
    }

    #[tokio::test]
    async fn all_provision_slice_routes_proxy_through_tls_rbac() {
        // ARRANGE
        let backend = MockBackend::start(echo_backend).expect("mock backend");
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let pool = provision_pool(socket_path);
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) = start_server(acceptor, false, pool, Some(admin_auth(&material))).await;
        let client = mtls_client(&addr, &material).await;
        let routes = provision_slice_routes();
        let tasks = spawn_route_checks(&client, &routes);

        // ACT
        let failures: Vec<String> = tasks.join_all().await.into_iter().flatten().collect();

        // ASSERT
        assert_eq!(routes.len(), 16, "expected provision slice routes");
        assert!(failures.is_empty(), "proxy failures: {failures:?}");
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn all_auth_routes_proxy_to_authd_socket_through_tls_rbac() {
        // ARRANGE
        let backend = MockBackend::start(echo_backend).expect("mock backend");
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let pool = auth_pool(socket_path);
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) = start_server(acceptor, false, pool, Some(admin_auth(&material))).await;
        let client = mtls_client(&addr, &material).await;
        let routes = auth_routes();
        let tasks = spawn_route_checks(&client, &routes);

        // ACT
        let failures: Vec<String> = tasks.join_all().await.into_iter().flatten().collect();

        // ASSERT
        assert_eq!(routes.len(), 7, "expected auth routes");
        assert!(failures.is_empty(), "proxy failures: {failures:?}");
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn all_power_routes_proxy_to_powerd_socket_through_tls_rbac() {
        // ARRANGE
        let backend = MockBackend::start(echo_backend).expect("mock backend");
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let pool = power_pool(socket_path);
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) = start_server(acceptor, false, pool, Some(admin_auth(&material))).await;
        let client = mtls_client(&addr, &material).await;
        let routes = power_routes();
        let tasks = spawn_route_checks(&client, &routes);

        // ACT
        let failures: Vec<String> = tasks.join_all().await.into_iter().flatten().collect();

        // ASSERT
        assert_eq!(routes.len(), 2, "expected power routes");
        assert!(failures.is_empty(), "proxy failures: {failures:?}");
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn install_stream_is_proxied_as_ndjson() {
        // ARRANGE
        let backend = MockBackend::start(install_backend).expect("mock backend");
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let pool = provision_pool(socket_path);
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) = start_server(acceptor, false, pool, Some(admin_auth(&material))).await;
        let mut client = mtls_client(&addr, &material).await;
        let request =
            api_http::client::empty_request(Method::Post, "/v1/install").expect("install request");

        // ACT
        let response = tokio::time::timeout(TIMEOUT, client.send(request))
            .await
            .expect("send timed out")
            .expect("send install request");
        let mut lines = api_http::ndjson::expect(response).await.expect("ndjson");
        let first = lines
            .next::<Event>()
            .await
            .expect("decode first")
            .expect("first event");
        let second = lines
            .next::<Event>()
            .await
            .expect("decode second")
            .expect("second event");
        let end = lines.next::<Event>().await.expect("decode end");

        // ASSERT
        assert_eq!(
            first,
            Event::Message {
                message: "installing".to_owned()
            }
        );
        assert_eq!(
            second,
            Event::Completed {
                ca_pem: "ca".to_owned(),
                client_cert_pem: "cert".to_owned(),
                server_name: "muak".to_owned(),
            }
        );
        assert!(end.is_none());
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn public_version_route_proxies_in_maintenance_without_certificate() {
        // ARRANGE
        let backend = MockBackend::start(version_backend).expect("mock backend");
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let pool = provision_pool(socket_path);
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let acceptor = apid::setup_tls(true).expect("ephemeral TLS");
        let server = tokio::spawn(serve_tls(listener, acceptor, true, pool, None));
        let mut client = http_client(&addr).await;
        let request =
            api_http::client::empty_request(Method::Get, "/v1/version").expect("version request");

        // ACT
        let info: Info = client.call(request, TIMEOUT).await.expect("version");

        // ASSERT
        assert_eq!(info.version, "v1.2.3");
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn protected_provision_route_requires_certificate() {
        // ARRANGE
        let backend = MockBackend::start(echo_backend).expect("mock backend");
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let pool = provision_pool(socket_path);
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) = start_server(acceptor, false, pool, Some(admin_auth(&material))).await;
        let mut anonymous = http_client(&addr).await;

        // ACT
        let (config_status, config_error) =
            fetch_error(&mut anonymous, Method::Get, "/v1/config").await;

        // ASSERT
        assert_eq!(config_status.as_u16(), Code::Unauthenticated.http_status());
        assert_eq!(config_error.code(), Code::Unauthenticated);
        server.abort();
        backend.shutdown().await;
    }
}
