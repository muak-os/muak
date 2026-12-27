//! Integration tests for connection preflight handling.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use anyhow::Result;
    use api::error::ApiError;
    use api::version::Info;
    use api_http::body::Body;
    use config::user::ServerContext;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::client::connection::{Connection, run_http_version_preflight};
    use tls_server::server::Acceptor;
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::mpsc;
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;
    use crate::common::{loaded_acceptor, material};

    fn version_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.uri.path() != "/v1/version" {
            return core::future::ready(Err(ApiError::invalid_request("unexpected URI")));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Info {
                version: "0.0.0-other".to_owned(),
            },
        ))
    }

    fn failing_handler(_request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        core::future::ready(Err(ApiError::unavailable("offline")))
    }

    async fn serve_tls(acceptor: Acceptor, stream: TcpStream) {
        if let Ok(tls) = acceptor.accept(stream).await {
            let _served = api_http::server::serve_connection(tls, version_handler).await;
        }
    }

    async fn accept_loop(
        listener: TcpListener,
        acceptor: Acceptor,
        accepts: mpsc::UnboundedSender<()>,
    ) {
        while let Ok((stream, _peer)) = listener.accept().await {
            let _sent = accepts.send(());
            let acceptor = acceptor.clone();
            let _task = tokio::spawn(serve_tls(acceptor, stream));
        }
    }

    fn accepted_count(accepted: &mut mpsc::UnboundedReceiver<()>) -> usize {
        let mut count = 0_usize;
        while accepted.try_recv().is_ok() {
            count = count.saturating_add(1);
        }

        count
    }

    #[tokio::test]
    async fn version_preflight_ignores_fetch_errors() {
        // ARRANGE
        let server = MockHttpServer::start(failing_handler);
        let mut connection = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        run_http_version_preflight(&mut connection, &console).await;

        // ASSERT
        server.shutdown().await;
    }

    #[tokio::test]
    async fn version_preflight_handles_successful_fetch() {
        // ARRANGE
        let server = MockHttpServer::start(version_handler);
        let mut connection = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        run_http_version_preflight(&mut connection, &console).await;

        // ASSERT
        server.shutdown().await;
    }

    #[tokio::test]
    async fn context_connection_reuses_cached_client_and_reconnects() {
        // ARRANGE
        let material = material();
        let (acceptor, _ca, _cert, _key) = loaded_acceptor(&material);
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind TLS listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let (accepts, mut accepted) = mpsc::unbounded_channel();
        let server = tokio::spawn(accept_loop(listener, acceptor, accepts));
        let context = ServerContext::from_pem(
            &addr,
            &material.ca_pem,
            &material.client_cert_pem,
            material.client_key_pem.as_bytes(),
        );
        let mut connection = Connection::context(context);

        // ACT
        let first_ready = connection
            .connect()
            .await
            .expect("first connect")
            .is_ready();
        let after_first = accepted_count(&mut accepted);
        let cached_ready = connection
            .connect()
            .await
            .expect("cached connect")
            .is_ready();
        let after_cached = accepted_count(&mut accepted);
        let reconnected_ready = connection.reconnect().await.expect("reconnect").is_ready();
        let after_reconnect = accepted_count(&mut accepted);

        // ASSERT
        assert!(first_ready);
        assert!(cached_ready);
        assert!(reconnected_ready);
        assert_eq!(after_first, 1);
        assert_eq!(after_cached, 0);
        assert_eq!(after_reconnect, 1);
        assert!(connection.is_connected());
        server.abort();
    }
}
