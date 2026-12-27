//! Integration tests for HTTP/2 JSON routing and TLS behavior.

extern crate alloc;

mod fixtures;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::time::Duration;

    use api::error::{ApiError, Code};
    use api::log::Entries;
    use api::route::Method;
    use api_http::body::Body;
    use api_http::client::Client;
    use apid::constants::{Backend, SocketPaths};
    use apid::proxy::BackendPool;
    use http_body_util::BodyExt as _;
    use hyper::body::Incoming;
    use hyper::header::CONTENT_TYPE;
    use hyper::{Request, Response, StatusCode};
    use tempfile::TempDir;
    use tls_client::client::Connector;
    use tls_client::tofu::State;
    use tls_server::server::Acceptor;
    use tokio::net::TcpListener;
    use tokio::sync::{Notify, mpsc, oneshot};

    use crate::fixtures::mock_backend::MockBackend;

    const ALPN_H2: &[u8] = b"h2";
    const ALPN: &[&[u8]] = &[ALPN_H2];
    const TIMEOUT: Duration = Duration::from_secs(2);

    async fn serve(
        listener: TcpListener,
        acceptor: Acceptor,
        maintenance_mode: bool,
        pool: Arc<BackendPool>,
    ) {
        apid::run_with_pool(
            &listener,
            &acceptor,
            core::future::pending::<()>(),
            maintenance_mode,
            pool,
            None,
        )
        .await;
    }

    fn unavailable_pool() -> (Arc<BackendPool>, TempDir) {
        let dir = TempDir::new().expect("temp dir");
        let socket_path = dir.path().join("unavailable.sock");
        let socket_text = socket_path.to_str().expect("socket path");
        let sockets = SocketPaths::default().with_socket(Backend::Granola, socket_text);

        (Arc::new(BackendPool::with_sockets(sockets)), dir)
    }

    async fn slow_backend(
        started: mpsc::Sender<()>,
        release: Arc<Notify>,
        _request: Request<Incoming>,
    ) -> Result<Response<Body>, ApiError> {
        let _sent = started.send(()).await;
        release.notified().await;

        api_http::json::response(StatusCode::OK, &Entries { entries: vec![] })
    }

    fn slow_backend_fixture(started: mpsc::Sender<()>, release: &Arc<Notify>) -> MockBackend {
        let handler_release = Arc::clone(release);
        MockBackend::start(move |request| {
            slow_backend(started.clone(), Arc::clone(&handler_release), request)
        })
        .expect("mock backend")
    }

    async fn serve_until_shutdown(
        listener: TcpListener,
        acceptor: Acceptor,
        pool: Arc<BackendPool>,
        shutdown: oneshot::Receiver<()>,
    ) {
        apid::run_with_pool(
            &listener,
            &acceptor,
            async move {
                let _received = shutdown.await;
            },
            true,
            pool,
            None,
        )
        .await;
    }

    async fn logs_call(mut client: Client) -> Result<Entries, ApiError> {
        let request =
            api_http::client::empty_request(Method::Get, "/v1/logs").expect("build request");

        client.call::<Entries>(request, TIMEOUT).await
    }

    async fn http_client(addr: &str) -> Client {
        let connector =
            Connector::tofu(addr, State::default(), None, ALPN).expect("TOFU client connector");
        let stream = connector.connect().await.expect("TLS connect");

        api_http::client::handshake(stream, TIMEOUT)
            .await
            .expect("HTTP/2 handshake")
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
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let error = api_http::json::expect::<Entries>(response)
            .await
            .expect_err("expected JSON error response");
        assert_eq!(content_type.as_deref(), Some("application/json"));

        (status, error)
    }

    fn assert_error(status: StatusCode, error: &ApiError, code: Code) {
        assert_eq!(status.as_u16(), code.http_status());
        assert_eq!(error.code(), code);
    }

    #[tokio::test]
    async fn maintenance_mode_returns_deterministic_json_route_and_auth_errors() {
        // ARRANGE
        let acceptor = apid::setup_tls(true).expect("ephemeral TLS config");
        let (pool, _dir) = unavailable_pool();
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let server = tokio::spawn(serve(listener, acceptor, true, pool));
        let mut client = http_client(&addr).await;

        // ACT
        let (process_status, process) =
            fetch_error(&mut client, Method::Get, "/v1/processes").await;
        let (version_status, version) = fetch_error(&mut client, Method::Get, "/v1/version").await;
        let (vm_status, vm) = fetch_error(&mut client, Method::Get, "/v1/vms").await;
        let (method_status, method_error) =
            fetch_error(&mut client, Method::Post, "/v1/logs").await;
        let (auth_status, auth_error) = fetch_error(&mut client, Method::Get, "/v1/services").await;
        let (logs_status, logs_error) =
            fetch_error(&mut client, Method::Get, "/v1/logs?service=kernel").await;

        // ASSERT
        assert_error(process_status, &process, Code::NotFound);
        assert_error(version_status, &version, Code::Unavailable);
        assert_error(vm_status, &vm, Code::Unauthenticated);
        assert_error(method_status, &method_error, Code::MethodNotAllowed);
        assert_error(auth_status, &auth_error, Code::Unauthenticated);
        assert_error(logs_status, &logs_error, Code::Unavailable);
        server.abort();
    }

    async fn fetch_raw(
        client: &mut Client,
        method: Method,
        path: &str,
    ) -> (StatusCode, Option<String>, String) {
        let request = api_http::client::empty_request(method, path).expect("build request");
        let response = tokio::time::timeout(TIMEOUT, client.send(request))
            .await
            .expect("send timed out")
            .expect("send request");
        let status = response.status();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = response
            .into_body()
            .collect()
            .await
            .expect("collect body")
            .to_bytes();

        (
            status,
            content_type,
            String::from_utf8(body.to_vec()).expect("UTF-8 body"),
        )
    }

    #[tokio::test]
    async fn json_error_responses_have_exact_shape_and_statuses() {
        // ARRANGE
        let acceptor = apid::setup_tls(true).expect("ephemeral TLS config");
        let (pool, _dir) = unavailable_pool();
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let server = tokio::spawn(serve(listener, acceptor, true, pool));
        let mut client = http_client(&addr).await;

        // ACT
        let (process_status, process_type, process_body) =
            fetch_raw(&mut client, Method::Get, "/v1/processes").await;
        let (method_status, method_type, method_body) =
            fetch_raw(&mut client, Method::Post, "/v1/logs").await;
        let (auth_status, auth_type, auth_body) =
            fetch_raw(&mut client, Method::Get, "/v1/vms").await;

        // ASSERT
        assert_eq!(process_status, StatusCode::NOT_FOUND);
        assert_eq!(process_type.as_deref(), Some("application/json"));
        assert_eq!(
            process_body,
            r#"{"code":"not_found","message":"route not found"}"#
        );
        assert_eq!(method_status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(method_type.as_deref(), Some("application/json"));
        assert_eq!(
            method_body,
            r#"{"code":"method_not_allowed","message":"method not allowed"}"#
        );
        assert_eq!(auth_status, StatusCode::UNAUTHORIZED);
        assert_eq!(auth_type.as_deref(), Some("application/json"));
        assert_eq!(
            auth_body,
            r#"{"code":"unauthenticated","message":"client certificate required"}"#
        );
        server.abort();
    }

    #[tokio::test]
    async fn shutdown_drains_in_flight_request_before_returning() {
        // ARRANGE
        let (started_tx, mut started_rx) = mpsc::channel(1);
        let release = Arc::new(Notify::new());
        let backend = slow_backend_fixture(started_tx, &release);
        let socket_path = backend.socket_path().to_str().expect("socket path");
        let sockets = SocketPaths::default().with_socket(Backend::Granola, socket_path);
        let pool = Arc::new(BackendPool::with_sockets(sockets));
        let acceptor = apid::setup_tls(true).expect("ephemeral TLS config");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let server = tokio::spawn(serve_until_shutdown(listener, acceptor, pool, shutdown_rx));
        let client = http_client(&addr).await;
        let call = tokio::spawn(logs_call(client));
        tokio::time::timeout(TIMEOUT, started_rx.recv())
            .await
            .expect("handler should start")
            .expect("started signal should be sent");

        // ACT
        let _sent = shutdown_tx.send(());
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(
            !server.is_finished(),
            "server must wait for the in-flight request"
        );
        release.notify_one();
        let reply = tokio::time::timeout(TIMEOUT, call)
            .await
            .expect("in-flight request must complete")
            .expect("call task")
            .expect("in-flight request result");
        tokio::time::timeout(TIMEOUT, server)
            .await
            .expect("server should return after shutdown")
            .expect("server task");

        // ASSERT
        assert_eq!(reply, Entries { entries: vec![] });
        backend.shutdown().await;
    }

    #[tokio::test]
    async fn installed_mode_requires_certificate_for_protected_granola_routes() {
        // ARRANGE
        let acceptor = apid::setup_tls(true).expect("ephemeral TLS config");
        let (pool, _dir) = unavailable_pool();
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let server = tokio::spawn(serve(listener, acceptor, false, pool));
        let mut client = http_client(&addr).await;

        // ACT
        let (logs_status, logs_error) = fetch_error(&mut client, Method::Get, "/v1/logs").await;
        let (services_status, services_error) =
            fetch_error(&mut client, Method::Get, "/v1/services").await;

        // ASSERT
        assert_error(logs_status, &logs_error, Code::Unauthenticated);
        assert_error(services_status, &services_error, Code::Unauthenticated);
        server.abort();
    }
}
