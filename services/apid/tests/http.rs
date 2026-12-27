//! Integration tests for HTTP/2 JSON routing and TLS behavior.

extern crate alloc;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::time::Duration;

    use api::error::{ApiError, Code};
    use api::log::Entries;
    use api::route::Method;
    use api_http::client::Client;
    use apid::proxy::BackendPool;
    use http_body_util::BodyExt as _;
    use hyper::StatusCode;
    use hyper::header::CONTENT_TYPE;
    use tempfile::TempDir;
    use tls_client::client::Connector;
    use tls_client::tofu::State;
    use tls_server::server::Acceptor;
    use tokio::net::TcpListener;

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

        (Arc::new(BackendPool::with_granola_socket(socket_text)), dir)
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
