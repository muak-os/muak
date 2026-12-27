//! TLS enrollment flow: CSR submission, approval polling, and acknowledgement.

use core::time::Duration;

use anyhow::{Context as _, Error as AnyhowError, Result};
use api::auth::{CsrState, SubmitCsrRequest, SubmitCsrResponse};
use api_http::client::auth;
use config::user::ClientConfig;
use tui::console::Console;
use tui::style::Role;

use super::REQUEST_TIMEOUT;
use crate::client::connection::{self, Connection};
use crate::client::connector;

const POLL_INTERVAL: Duration = Duration::from_secs(3);

/// Submits a certificate signing request to the server.
///
/// # Errors
///
/// Returns an error when the CSR cannot be encoded or the request fails.
pub async fn submit_csr(connection: &mut Connection, csr_pem: String) -> Result<SubmitCsrResponse> {
    let client = connection.connect().await?;

    Ok(auth::submit_csr(client, &SubmitCsrRequest { csr_pem }, REQUEST_TIMEOUT).await?)
}

/// Fetches the enrollment status for a CSR fingerprint.
///
/// # Errors
///
/// Returns an error when the request cannot be built or fails.
pub async fn fetch_status(connection: &mut Connection, fingerprint: &str) -> Result<CsrState> {
    let client = connection.connect().await?;
    let status = auth::csr_status(client, fingerprint, REQUEST_TIMEOUT).await?;

    Ok(status)
}

/// Checks the CSR status, reconnecting the connection and retrying transport failures.
///
/// # Errors
///
/// Returns an error when the connection or status request fails for non-transport reasons.
pub async fn check_status(
    connection: &mut Connection,
    fingerprint: &str,
) -> Result<Option<CsrState>> {
    let result = match connection.connect().await {
        Ok(client) => auth::csr_status(client, fingerprint, REQUEST_TIMEOUT)
            .await
            .map_err(AnyhowError::from),
        Err(error) if connection::is_transport_error(&error) => return Ok(None),
        Err(error) => return Err(error),
    };

    match result {
        Ok(status) => Ok(Some(status)),
        Err(error) if connection::is_transport_error(&error) => {
            connection.disconnect();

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
pub async fn ack(connection: &mut Connection, fingerprint: &str) -> Result<()> {
    let client = connection.connect().await?;
    auth::ack_enrollment(client, fingerprint, REQUEST_TIMEOUT).await?;

    Ok(())
}

/// Acknowledges a completed enrollment when a client connection is available.
pub async fn ack_if_connected(connection: &mut Connection, fingerprint: &str) {
    if connection.is_connected() {
        let _ack_result = ack(connection, fingerprint).await;
    }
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
            let (client, server_fp) = connector::connect_tls_insecure(endpoint).await?;
            let mut connection = Connection::client(client);
            let _submitted = submit_csr(&mut connection, csr_pem)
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
    let mut connection = Connection::pinned(endpoint.to_owned(), server_fingerprint.to_owned());

    loop {
        let status = match check_status(&mut connection, fingerprint).await {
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

                ack_if_connected(&mut connection, fingerprint).await;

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

fn short_fingerprint(fp: &str) -> &str {
    fp.get(..16).unwrap_or(fp)
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::REQUEST_TIMEOUT;

    #[test]
    fn enrollment_poll_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }
}
