//! TLS HTTP/2 integration tests for migrated granola routes through apid.

extern crate alloc;

mod common;
mod fixtures;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::future::Ready;
    use core::time::Duration;

    use api::error::{ApiError, Code};
    use api::log::{Entries, Entry, Level, Stream};
    use api::route::Method;
    use api::service::{Health, List, State as ApiState, Status};
    use api_http::body::Body;
    use api_http::client::Client;
    use apid::constants::{Backend, SocketPaths};
    use apid::proxy::BackendPool;
    use config::auth::{State, User};
    use config::permission::Permission;
    use hyper::body::{Bytes, Incoming};
    use hyper::header::CONTENT_TYPE;
    use hyper::{Request, Response, StatusCode};
    use tempfile::TempDir;
    use tls_client::client::Connector;
    use tls_client::tofu::State as TofuState;
    use tls_server::server::Acceptor;
    use tokio::net::{TcpListener, UnixListener};
    use tokio::sync::{Notify, mpsc};
    use tokio::task::JoinHandle;

    use crate::common::{self, Material};
    use crate::fixtures::mock_backend::MockBackend;

    const ALPN_H2: &[u8] = b"h2";
    const ALPN: &[&[u8]] = &[ALPN_H2];
    const TIMEOUT: Duration = Duration::from_secs(2);
    const SHORT_TIMEOUT: Duration = Duration::from_millis(50);
    const STREAM_LINE_ONE: &[u8] =
        b"{\"timestamp\":1,\"service\":\"kernel\",\"stream\":\"stdout\",\"message\":\"first\",\"level\":\"info\"}\n";
    const STREAM_LINE_TWO: &[u8] =
        b"{\"timestamp\":2,\"service\":\"kernel\",\"stream\":\"stdout\",\"message\":\"second\",\"level\":\"warn\"}\n";
    const SLOW_LINE: &[u8] =
        b"{\"timestamp\":3,\"service\":\"kernel\",\"stream\":\"stderr\",\"message\":\"late\",\"level\":\"error\"}\n";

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

    fn auth_state(fingerprint: &str, permissions: Vec<Permission>) -> State {
        State {
            users: vec![User {
                fingerprint: fingerprint.to_owned(),
                permissions,
            }],
            revoked: Vec::new(),
        }
    }

    fn log_entries() -> Entries {
        Entries {
            entries: vec![Entry {
                timestamp: 42,
                service: "kernel".to_owned(),
                stream: Stream::Stderr,
                message: "boom".to_owned(),
                level: Level::Error,
            }],
        }
    }

    fn service_list() -> List {
        List {
            states: vec![ApiState {
                name: "apid".to_owned(),
                status: Status::Ready,
                restarts: 1,
                pid: Some(7),
                health: Some(Health::Degraded),
                last_message: Some(String::new()),
            }],
        }
    }

    fn logs_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let expected = parts.method.as_str() == "GET"
            && parts.uri.path() == "/v1/logs"
            && parts.uri.query() == Some("service=kernel&tail=2");
        if !expected {
            return core::future::ready(Err(ApiError::invalid_request("unexpected logs request")));
        }

        core::future::ready(api_http::json::response(StatusCode::OK, &log_entries()))
    }

    fn services_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let expected = parts.method.as_str() == "GET"
            && parts.uri.path() == "/v1/services"
            && parts.uri.query().is_none();
        if !expected {
            return core::future::ready(Err(ApiError::invalid_request(
                "unexpected services request",
            )));
        }

        core::future::ready(api_http::json::response(StatusCode::OK, &service_list()))
    }

    fn follow_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let expected = parts.method.as_str() == "GET"
            && parts.uri.path() == "/v1/logs/follow"
            && parts.uri.query() == Some("service=kernel");
        if !expected {
            return core::future::ready(Err(ApiError::invalid_request(
                "unexpected follow request",
            )));
        }
        let (tx, rx) = mpsc::channel(2);
        tokio::spawn(async move {
            let _first = tx.send(Bytes::from_static(STREAM_LINE_ONE)).await;
            let _second = tx.send(Bytes::from_static(STREAM_LINE_TWO)).await;
        });

        core::future::ready(Ok(api_http::ndjson::response(rx)))
    }

    fn slow_follow_handler(
        request: Request<Incoming>,
        release: Arc<Notify>,
    ) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let expected = parts.method.as_str() == "GET"
            && parts.uri.path() == "/v1/logs/follow"
            && parts.uri.query().is_none();
        if !expected {
            return core::future::ready(Err(ApiError::invalid_request(
                "unexpected slow follow request",
            )));
        }
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            release.notified().await;
            let _sent = tx.send(Bytes::from_static(SLOW_LINE)).await;
        });

        core::future::ready(Ok(api_http::ndjson::response(rx)))
    }

    async fn accept_and_drop(listener: UnixListener) {
        let (stream, _peer) = listener.accept().await.expect("accept stalled client");
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(stream);
    }

    fn slow_follow(
        release: &Arc<Notify>,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> + Send + Sync + 'static
    {
        let release = Arc::clone(release);

        move |request| slow_follow_handler(request, Arc::clone(&release))
    }

    fn granola_pool(backend: &MockBackend) -> Arc<BackendPool> {
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let sockets = SocketPaths::default().with_socket(Backend::Granola, socket_path);

        Arc::new(BackendPool::with_sockets(sockets))
    }

    fn authorized_auth(material: &Material) -> State {
        auth_state(&material.client_fingerprint, vec![Permission::SystemRead])
    }

    #[tokio::test]
    async fn logs_json_passthrough_through_tls_rbac() {
        // ARRANGE
        let backend = MockBackend::start(logs_handler).expect("mock backend");
        let pool = granola_pool(&backend);
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) =
            start_server(acceptor, false, pool, Some(authorized_auth(&material))).await;
        let mut client = mtls_client(&addr, &material).await;
        let request =
            api_http::client::empty_request(Method::Get, "/v1/logs?service=kernel&tail=2")
                .expect("build logs request");

        // ACT
        let result = client.call::<Entries>(request, TIMEOUT).await;

        // ASSERT
        assert_eq!(result.expect("logs passthrough"), log_entries());
        assert_eq!(backend.connections(), 1);
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn services_json_passthrough_through_tls_rbac() {
        // ARRANGE
        let backend = MockBackend::start(services_handler).expect("mock backend");
        let pool = granola_pool(&backend);
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) =
            start_server(acceptor, false, pool, Some(authorized_auth(&material))).await;
        let mut client = mtls_client(&addr, &material).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/services")
            .expect("build services request");

        // ACT
        let result = client.call::<List>(request, TIMEOUT).await;

        // ASSERT
        assert_eq!(result.expect("services passthrough"), service_list());
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn follow_streams_ndjson_through_tls_rbac() {
        // ARRANGE
        let backend = MockBackend::start(follow_handler).expect("mock backend");
        let pool = granola_pool(&backend);
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) =
            start_server(acceptor, false, pool, Some(authorized_auth(&material))).await;
        let mut client = mtls_client(&addr, &material).await;
        let request =
            api_http::client::empty_request(Method::Get, "/v1/logs/follow?service=kernel")
                .expect("build follow request");

        // ACT
        let response = tokio::time::timeout(TIMEOUT, client.send(request))
            .await
            .expect("send timed out")
            .expect("send follow request");
        let status = response.status();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let mut lines = api_http::ndjson::expect(response)
            .await
            .expect("ndjson response");
        let first = tokio::time::timeout(TIMEOUT, lines.next::<Entry>())
            .await
            .expect("first frame timed out")
            .expect("decode first frame")
            .expect("first entry");
        let second = tokio::time::timeout(TIMEOUT, lines.next::<Entry>())
            .await
            .expect("second frame timed out")
            .expect("decode second frame")
            .expect("second entry");
        let end = tokio::time::timeout(TIMEOUT, lines.next::<Entry>())
            .await
            .expect("end timed out")
            .expect("decode end");

        // ASSERT
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("application/x-ndjson"));
        assert_eq!(first.message, "first");
        assert_eq!(first.level, Level::Info);
        assert_eq!(second.message, "second");
        assert_eq!(second.level, Level::Warn);
        assert!(end.is_none());
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn long_lived_stream_stays_open_past_short_timeout_until_backend_closes() {
        // ARRANGE
        let release = Arc::new(Notify::new());
        let backend = MockBackend::start(slow_follow(&release)).expect("mock backend");
        let pool = granola_pool(&backend);
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (addr, server) =
            start_server(acceptor, false, pool, Some(authorized_auth(&material))).await;
        let mut client = mtls_client(&addr, &material).await;
        let request = api_http::client::empty_request(Method::Get, "/v1/logs/follow")
            .expect("build follow request");

        // ACT
        let response = tokio::time::timeout(TIMEOUT, client.send(request))
            .await
            .expect("send timed out")
            .expect("send follow request");
        let mut lines = api_http::ndjson::expect(response)
            .await
            .expect("ndjson response");
        let early = tokio::time::timeout(SHORT_TIMEOUT, lines.next::<Entry>()).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        release.notify_one();
        let entry = tokio::time::timeout(TIMEOUT, lines.next::<Entry>())
            .await
            .expect("stream did not deliver after short timeout")
            .expect("decode entry")
            .expect("entry");
        let end = tokio::time::timeout(TIMEOUT, lines.next::<Entry>())
            .await
            .expect("end timed out")
            .expect("decode end");

        // ASSERT
        assert!(early.is_err(), "stream must stay open beyond short timeout");
        assert_eq!(entry.message, "late");
        assert_eq!(entry.level, Level::Error);
        assert!(end.is_none());
        server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn authorized_fixture_user_succeeds_and_missing_permission_is_403() {
        // ARRANGE
        let backend = MockBackend::start(services_handler).expect("mock backend");
        let pool = granola_pool(&backend);
        let material = common::material();
        let (acceptor, _files) = common::loaded_acceptor(&material);
        let (allowed_addr, allowed_server) = start_server(
            acceptor.clone(),
            false,
            Arc::clone(&pool),
            Some(auth_state(
                &material.client_fingerprint,
                vec![Permission::SystemRead],
            )),
        )
        .await;
        let (denied_addr, denied_server) = start_server(
            acceptor,
            false,
            pool,
            Some(auth_state(
                &material.client_fingerprint,
                vec![Permission::VmRead],
            )),
        )
        .await;
        let mut allowed_client = mtls_client(&allowed_addr, &material).await;
        let mut denied_client = mtls_client(&denied_addr, &material).await;

        // ACT
        let allowed = allowed_client
            .call::<List>(
                api_http::client::empty_request(Method::Get, "/v1/services").expect("request"),
                TIMEOUT,
            )
            .await;
        let denied_request =
            api_http::client::empty_request(Method::Get, "/v1/services").expect("request");
        let denied_response = tokio::time::timeout(TIMEOUT, denied_client.send(denied_request))
            .await
            .expect("denied send timed out")
            .expect("send denied request");
        let denied_status = denied_response.status();
        let denied_error = api_http::json::expect::<List>(denied_response)
            .await
            .expect_err("denied request must return JSON error");

        // ASSERT
        assert_eq!(
            allowed.expect("authorized services request"),
            service_list()
        );
        assert_eq!(denied_status.as_u16(), Code::PermissionDenied.http_status());
        assert_eq!(denied_error.code(), Code::PermissionDenied);
        allowed_server.abort();
        denied_server.abort();
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn connection_dropped_granola_backend_returns_503_json_unavailable() {
        // ARRANGE
        let dir = TempDir::new().expect("temp dir");
        let socket_path = dir.path().join("dropped.sock");
        let listener = UnixListener::bind(&socket_path).expect("bind dropped socket");
        let stalled = tokio::spawn(accept_and_drop(listener));
        let socket_text = socket_path.to_str().expect("socket path");
        let sockets = SocketPaths::default().with_socket(Backend::Granola, socket_text);
        let pool = Arc::new(BackendPool::with_sockets(sockets));
        let acceptor = apid::setup_tls(true).expect("ephemeral TLS config");
        let (addr, server) = start_server(acceptor, true, pool, None).await;
        let mut client = http_client(&addr).await;
        let request =
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("build logs request");

        // ACT
        let response = tokio::time::timeout(TIMEOUT, client.send(request))
            .await
            .expect("stalled backend request timed out")
            .expect("send request");
        let status = response.status();
        let error = api_http::json::expect::<Entries>(response)
            .await
            .expect_err("stalled backend must return JSON error");

        // ASSERT
        assert_eq!(status.as_u16(), 503);
        assert_eq!(error.code(), Code::Unavailable);
        assert!(error.message().contains("backend socket"));
        assert!(error.message().contains(socket_text));
        server.abort();
        stalled.abort();
    }
}
