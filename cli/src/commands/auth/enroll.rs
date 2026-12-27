//! TLS enrollment flow: CSR submission, approval polling, and acknowledgement.

use core::time::Duration;

use anyhow::{Context as _, Error as AnyhowError, Result};
use api::auth::{CsrState, SubmitCsrRequest, SubmitCsrResponse};
use api::error::{ApiError, Code};
use api::route::Method;
use api_http::client::Client;
use config::user::ClientConfig;
use tui::console::Console;
use tui::style::Role;

use super::REQUEST_TIMEOUT;
use crate::client::connector;

const POLL_INTERVAL: Duration = Duration::from_secs(3);

/// Submits a certificate signing request to the server.
///
/// # Errors
///
/// Returns an error when the CSR cannot be encoded or the request fails.
pub async fn submit_csr(client: &mut Client, csr_pem: String) -> Result<SubmitCsrResponse> {
    let request = api_http::client::json_request(
        Method::Post,
        "/v1/auth/csrs",
        &SubmitCsrRequest { csr_pem },
    )?;

    Ok(client.call(request, REQUEST_TIMEOUT).await?)
}

/// Fetches the enrollment status for a CSR fingerprint.
///
/// # Errors
///
/// Returns an error when the request cannot be built or fails.
pub async fn fetch_status(client: &mut Client, fingerprint: &str) -> Result<CsrState> {
    let path = format!("/v1/auth/csrs/{fingerprint}");
    let request = api_http::client::empty_request(Method::Get, &path)?;
    let status = client.call(request, REQUEST_TIMEOUT).await?;

    Ok(status)
}

/// Checks the CSR status, reconnecting pinned TLS and retrying transport failures.
///
/// # Errors
///
/// Returns an error when the connection or status request fails for non-transport reasons.
pub async fn check_status(
    client: &mut Option<Client>,
    endpoint: &str,
    server_fingerprint: &str,
    fingerprint: &str,
) -> Result<Option<CsrState>> {
    if client.is_none() {
        match connector::connect_http_pinned(endpoint, server_fingerprint).await {
            Ok(connected) => *client = Some(connected),
            Err(error) if is_transport(&error) => return Ok(None),
            Err(error) => return Err(error),
        }
    }

    let Some(active) = client.as_mut() else {
        return Ok(None);
    };

    match fetch_status(active, fingerprint).await {
        Ok(status) => Ok(Some(status)),
        Err(error) if is_transport(&error) => {
            *client = None;

            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// Acknowledges a completed enrollment for a CSR fingerprint.
///
/// # Errors
///
/// Returns an error when the request cannot be built or fails.
pub async fn ack(client: &mut Client, fingerprint: &str) -> Result<()> {
    let path = format!("/v1/auth/enrollments/{fingerprint}/ack");
    let request = api_http::client::empty_request(Method::Post, &path)?;
    client.call_empty(request, REQUEST_TIMEOUT).await?;

    Ok(())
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
            let (mut client, server_fp) = connector::connect_http_insecure(endpoint).await?;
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
    let mut client = None;

    loop {
        let status =
            match check_status(&mut client, endpoint, server_fingerprint, fingerprint).await {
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

fn is_transport(error: &AnyhowError) -> bool {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<ApiError>())
        .is_some_and(|error| matches!(error.code(), Code::Unavailable | Code::Timeout))
}

async fn ack_if_connected(client: &mut Option<Client>, fingerprint: &str) {
    if let Some(active) = client.as_mut() {
        let _ack_result = ack(active, fingerprint).await;
    }
}

fn short_fingerprint(fp: &str) -> &str {
    fp.get(..16).unwrap_or(fp)
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use anyhow::Error as AnyhowError;
    use api::auth::CsrState;
    use api::error::{ApiError, Code};

    use super::{REQUEST_TIMEOUT, is_transport};

    #[test]
    fn enrollment_poll_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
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
        let retry_unavailable = is_transport(&unavailable);
        let retry_timeout = is_transport(&timed_out);
        let retry_not_found = is_transport(&not_found);
        let retry_invalid = is_transport(&invalid);

        // ASSERT
        assert!(retry_unavailable);
        assert!(retry_timeout);
        assert!(!retry_not_found);
        assert!(!retry_invalid);
    }
}
