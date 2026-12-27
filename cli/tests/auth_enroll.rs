//! Integration tests for the `auth enroll` HTTP flow.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use anyhow::Error as AnyhowError;
    use api::auth::CsrState;
    use api::error::{ApiError, Code};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::client::connection::{Session, is_transport_error};
    use muakctl::commands::auth::enroll::{ack, ack_if_connected, check_status, fetch_status};
    use tls_server::server::Acceptor;
    use tokio::net::{TcpListener, TcpStream};
    use tokio::task::JoinHandle;

    use crate::common::http::MockHttpServer;

    fn state_handler(
        state: CsrState,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> + Clone {
        move |request: Request<Incoming>| {
            let (parts, _body) = request.into_parts();
            let method = parts.method.as_str();
            let ready_state =
                || core::future::ready(api_http::json::response(StatusCode::OK, &state));

            match (method, parts.uri.path()) {
                ("GET", "/v1/auth/csrs/fp") => ready_state(),
                (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
            }
        }
    }

    fn ack_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let method = parts.method.as_str();

        match (method, parts.uri.path()) {
            ("POST", "/v1/auth/enrollments/fp/ack") => {
                core::future::ready(Ok(api_http::json::no_content()))
            }
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    fn ack_failure_handler(_request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        core::future::ready(Err(ApiError::unavailable("ack unavailable")))
    }

    async fn assert_status_decodes(state: CsrState) {
        let server = MockHttpServer::start(state_handler(state.clone()));
        let mut client = server.connect().await;
        let actual = fetch_status(&mut client, "fp")
            .await
            .expect("csr state fetch");
        assert_eq!(actual, state);
        server.shutdown().await;
    }

    #[tokio::test]
    async fn fetch_status_decodes_every_csr_state() {
        // ARRANGE / ACT / ASSERT
        assert_status_decodes(CsrState::Pending).await;
        assert_status_decodes(CsrState::Approved {
            cert_pem: "cert".to_owned(),
            ca_pem: "ca".to_owned(),
            server_name: "muak".to_owned(),
        })
        .await;
        assert_status_decodes(CsrState::Rejected).await;
        assert_status_decodes(CsrState::NotFound).await;
    }

    #[tokio::test]
    async fn ack_uses_no_content_and_best_effort_callers_ignore_errors() {
        // ARRANGE
        let server = MockHttpServer::start(ack_handler);
        let mut client = server.connect().await;

        // ACT
        let result = ack(&mut client, "fp").await;

        // ASSERT
        result.expect("ack should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn ack_if_connected_ignores_ack_failures() {
        // ARRANGE
        let server = MockHttpServer::start(ack_failure_handler);
        let client = server.connect().await;
        let mut connected = Some(client);

        // ACT
        ack_if_connected(&mut connected, "fp").await;
        let still_connected = connected.is_some();

        // ASSERT
        assert!(still_connected);
        server.shutdown().await;
    }

    #[test]
    fn csr_state_rejection_and_missing_are_distinct() {
        // ARRANGE
        let rejected = CsrState::Rejected;
        let missing = CsrState::NotFound;

        // ACT / ASSERT
        assert_ne!(rejected, missing);
        assert_eq!(Code::NotFound.http_status(), 404);
    }

    #[test]
    fn transport_classification_only_retries_unavailable_and_timeout() {
        // ARRANGE
        let unavailable = AnyhowError::new(ApiError::unavailable("down"));
        let timed_out = AnyhowError::new(ApiError::timeout("slow"));
        let not_found = AnyhowError::new(ApiError::not_found("missing"));
        let invalid = AnyhowError::new(ApiError::invalid_request("bad"));

        // ACT
        let retry_unavailable = is_transport_error(&unavailable);
        let retry_timeout = is_transport_error(&timed_out);
        let retry_not_found = is_transport_error(&not_found);
        let retry_invalid = is_transport_error(&invalid);

        // ASSERT
        assert!(retry_unavailable);
        assert!(retry_timeout);
        assert!(!retry_not_found);
        assert!(!retry_invalid);
    }

    async fn serve_pending(stream: TcpStream, acceptor: Acceptor) {
        let Ok(tls) = acceptor.accept(stream).await else {
            return;
        };
        let _served =
            api_http::server::serve_connection(tls, state_handler(CsrState::Pending)).await;
    }

    async fn accept_pending_loop(listener: TcpListener, acceptor: Acceptor) {
        while let Ok((stream, _peer)) = listener.accept().await {
            let acceptor = acceptor.clone();
            let _task = tokio::spawn(serve_pending(stream, acceptor));
        }
    }

    fn accept_pending(listener: TcpListener, acceptor: Acceptor) -> JoinHandle<()> {
        tokio::spawn(accept_pending_loop(listener, acceptor))
    }

    fn pending_acceptor() -> (Acceptor, String) {
        let (ca_signer, ca_cert) = pki::cert::generate_ca("Test CA", "Muak").expect("generate CA");
        let ca_pem = pki::pem::encode_cert(&ca_cert).expect("encode CA");
        let (server_signer, server_cert) =
            pki::cert::generate_server("muak-server", "Muak", &ca_signer, &ca_cert)
                .expect("generate server cert");
        let server_cert_pem = pki::pem::encode_cert(&server_cert).expect("encode server cert");
        let server_key_pem =
            pki::pem::encode_pkcs8(server_signer.pkcs8_der()).expect("encode server key");
        let acceptor = Acceptor::from_pem(
            ca_pem.as_bytes(),
            server_cert_pem.as_bytes(),
            server_key_pem.as_bytes(),
            &[b"h2"],
        )
        .expect("acceptor");
        let pin = pki::cert::compute_fingerprint(&server_cert).expect("server pin");

        (acceptor, pin)
    }

    #[tokio::test]
    async fn check_status_reconnects_pinned_tls_after_connect_failure() {
        // ARRANGE
        let (acceptor, pin) = pending_acceptor();
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let server = accept_pending(listener, acceptor);
        let closed = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind closed port");
        let closed_addr = closed.local_addr().expect("closed addr").to_string();
        drop(closed);
        let closed_session = Session::Pinned {
            endpoint: closed_addr,
            server_fingerprint: pin.clone(),
        };
        let session = Session::Pinned {
            endpoint: addr,
            server_fingerprint: pin,
        };
        let mut client = None;

        // ACT
        let retry = check_status(&mut client, &closed_session, "fp").await;
        let dropped_after_failure = client.is_none();
        let connected = check_status(&mut client, &session, "fp").await;

        // ASSERT
        assert!(retry.expect("transport failure is retryable").is_none());
        assert!(dropped_after_failure);
        assert_eq!(connected.expect("status fetch"), Some(CsrState::Pending));
        assert!(client.is_some());
        server.abort();
    }
}
