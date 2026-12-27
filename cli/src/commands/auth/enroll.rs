//! TLS enrollment flow: CSR submission, approval polling, and acknowledgement.

use core::time::Duration;

use anyhow::{Context as _, Result};
use api::auth::{CsrState, SubmitCsrRequest, SubmitCsrResponse};
use api::route::Method;
use api_http::client::Client;
use config::user::ClientConfig;
use tui::console::Console;
use tui::style::Role;

use super::REQUEST_TIMEOUT;
use crate::client::connection::{self, Session};
use crate::client::connector;

const POLL_INTERVAL: Duration = Duration::from_secs(3);

pub(crate) async fn submit_csr(client: &mut Client, csr_pem: String) -> Result<SubmitCsrResponse> {
    let request = api_http::client::json_request(
        Method::Post,
        "/v1/auth/csrs",
        &SubmitCsrRequest { csr_pem },
    )?;

    Ok(client.call(request, REQUEST_TIMEOUT).await?)
}

/// Enrolls with a server by generating a CSR and polling for approval.
pub(crate) async fn enroll(endpoint: &str, console: &Console) -> Result<()> {
    let mut config = ClientConfig::load()?;

    if config.has_credentials_for_endpoint(endpoint) {
        console.line(Role::Info, &format!("Already authenticated to {endpoint}."))?;
        console.write(&format!(
            "Use '{}' to re-enroll.\n",
            console.paint("muakctl context remove <name>", Role::Accent)
        ))?;

        return Ok(());
    }

    let (fingerprint, key_pem, server_fingerprint) =
        if let Some(pending) = config.get_pending(endpoint) {
            console.write(&format!(
                "Resuming pending enrollment for {}\n",
                console.paint(endpoint, Role::Accent)
            ))?;
            let key_pem = pending.key_pem()?;

            (
                pending.fingerprint.clone(),
                key_pem,
                pending.server_fingerprint.clone(),
            )
        } else {
            console.line(Role::Info, "Generating key pair...")?;
            let (key_pem, csr_pem) = pki::csr::generate("muak-client", "Muak")?;
            let fingerprint = pki::csr::compute_fingerprint(&csr_pem)?;

            console.line(Role::Info, "Submitting certificate request...")?;
            let (mut client, server_fp) = connector::connect_tls_insecure(endpoint).await?;
            let _submitted = submit_csr(&mut client, csr_pem)
                .await
                .context("Failed to submit CSR")?;

            config.start_enrollment(endpoint, &key_pem, &fingerprint, &server_fp);
            config.save()?;

            (fingerprint, key_pem, server_fp)
        };

    let display_fp = short_fingerprint(&fingerprint);
    console.write(&format!(
        "\nFingerprint: {}\n",
        console.paint(display_fp, Role::Highlight)
    ))?;
    console.write(&format!(
        "Ask an admin to run: {} {}...\n",
        console.paint("muakctl auth approve", Role::Positive),
        display_fp
    ))?;

    wait_for_approval(
        endpoint,
        &fingerprint,
        &key_pem,
        &server_fingerprint,
        console,
    )
    .await
}

async fn wait_for_approval(
    endpoint: &str,
    fingerprint: &str,
    key_pem: &str,
    server_fingerprint: &str,
    console: &Console,
) -> Result<()> {
    let spinner = console.spinner("Waiting for admin approval... (Ctrl+C to resume later)")?;
    let session = Session::Pinned {
        endpoint: endpoint.to_owned(),
        server_fingerprint: server_fingerprint.to_owned(),
    };
    let mut client = None;

    loop {
        let status = match check_status(&mut client, &session, fingerprint).await {
            Ok(Some(status)) => status,
            Ok(None) => {
                tokio::time::sleep(POLL_INTERVAL).await;
                continue;
            }
            Err(error) => return Err(error).context("Failed to check CSR status"),
        };

        match status {
            CsrState::Pending => {}
            CsrState::Approved {
                cert_pem,
                ca_pem,
                server_name,
            } => {
                spinner.success("Approved!")?;

                let mut config = ClientConfig::load()?;
                let name = config.complete_enrollment(
                    endpoint,
                    &server_name,
                    &ca_pem,
                    &cert_pem,
                    key_pem.as_bytes(),
                );
                config.save()?;

                ack_if_connected(&mut client, fingerprint).await;

                console.line(
                    Role::Accent,
                    &format!("Context '{name}' created and set as current."),
                )?;

                return Ok(());
            }
            CsrState::Rejected => {
                spinner.fail("Request was rejected by admin.")?;
                let mut config = ClientConfig::load()?;
                config.cancel_enrollment(endpoint);
                config.save()?;

                return Ok(());
            }
            CsrState::NotFound => {
                spinner.fail("CSR not found on server (may have expired).")?;
                console.line(Role::Info, "Run the command again to submit a new request.")?;
                let mut config = ClientConfig::load()?;
                config.cancel_enrollment(endpoint);
                config.save()?;

                return Ok(());
            }
        }

        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn check_status(
    client: &mut Option<Client>,
    session: &Session,
    fingerprint: &str,
) -> Result<Option<CsrState>> {
    if client.is_none() {
        match session.connect().await {
            Ok(connected) => *client = Some(connected),
            Err(error) if connection::is_transport_error(&error) => return Ok(None),
            Err(error) => return Err(error),
        }
    }

    let Some(active) = client.as_mut() else {
        return Ok(None);
    };

    match fetch_status(active, fingerprint).await {
        Ok(status) => Ok(Some(status)),
        Err(error) if connection::is_transport_error(&error) => {
            *client = None;

            Ok(None)
        }
        Err(error) => Err(error),
    }
}

async fn fetch_status(client: &mut Client, fingerprint: &str) -> Result<CsrState> {
    let path = format!("/v1/auth/csrs/{fingerprint}");
    let request = api_http::client::empty_request(Method::Get, &path)?;
    let status = client.call(request, REQUEST_TIMEOUT).await?;

    Ok(status)
}

async fn ack_if_connected(client: &mut Option<Client>, fingerprint: &str) {
    if let Some(active) = client.as_mut() {
        let _ack_result = ack(active, fingerprint).await;
    }
}

async fn ack(client: &mut Client, fingerprint: &str) -> Result<()> {
    let path = format!("/v1/auth/enrollments/{fingerprint}/ack");
    let request = api_http::client::empty_request(Method::Post, &path)?;
    client.call_empty(request, REQUEST_TIMEOUT).await?;

    Ok(())
}

fn short_fingerprint(fp: &str) -> &str {
    fp.get(..16).unwrap_or(fp)
}

#[cfg(test)]
mod tests {
    use core::future::Ready;
    use core::time::Duration;

    use anyhow::Error as AnyhowError;
    use api::auth::CsrState;
    use api::error::{ApiError, Code};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tls_server::server::Acceptor;
    use tokio::net::{TcpListener, TcpStream};
    use tokio::task::JoinHandle;

    use super::*;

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

    #[test]
    fn enrollment_poll_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }

    async fn assert_status_decodes(state: CsrState) {
        let server =
            MockHttpServer::start(state_handler(state.clone())).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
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
        let server = MockHttpServer::start(ack_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");

        // ACT
        let result = ack(&mut client, "fp").await;

        // ASSERT
        result.expect("ack should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn ack_if_connected_ignores_ack_failures() {
        // ARRANGE
        let server = MockHttpServer::start(ack_failure_handler).expect("start mock server");
        let client = server.connect().await.expect("connect mock server");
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

    #[test]
    fn transport_classification_only_retries_unavailable_and_timeout() {
        // ARRANGE
        let unavailable = AnyhowError::new(ApiError::unavailable("down"));
        let timed_out = AnyhowError::new(ApiError::timeout("slow"));
        let not_found = AnyhowError::new(ApiError::not_found("missing"));
        let invalid = AnyhowError::new(ApiError::invalid_request("bad"));

        // ACT
        let retry_unavailable = connection::is_transport_error(&unavailable);
        let retry_timeout = connection::is_transport_error(&timed_out);
        let retry_not_found = connection::is_transport_error(&not_found);
        let retry_invalid = connection::is_transport_error(&invalid);

        // ASSERT
        assert!(retry_unavailable);
        assert!(retry_timeout);
        assert!(!retry_not_found);
        assert!(!retry_invalid);
    }
}
