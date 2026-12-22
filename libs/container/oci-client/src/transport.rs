//! Shared HTTP transports and client construction.

use core::time::Duration;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use http_body_util::Full;
use hyper::body::Bytes;
#[cfg(feature = "https")]
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
#[cfg(feature = "https")]
use rustls::crypto::{CryptoProvider, ring};

#[cfg(feature = "https")]
use crate::error::ClientError;
use crate::error::Result;

/// Deadline for establishing a TCP connection to a registry.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Shared transports per registry host, so connection pools and TLS sessions are reused across pulls.
static TRANSPORTS: OnceLock<Mutex<HashMap<String, Transport>>> = OnceLock::new();

#[cfg(feature = "https")]
type Connector = hyper_rustls::HttpsConnector<HttpConnector>;

#[cfg(not(feature = "https"))]
type Connector = HttpConnector;

/// Cloneable HTTP client for all registries.
pub type Transport = Client<Connector, Full<Bytes>>;

/// Build a reusable client supporting both HTTPS and plain HTTP.
///
/// # Errors
///
/// Returns an error when the TLS connector cannot be built from the bundled Mozilla roots.
#[cfg(feature = "https")]
pub fn build_client() -> Result<Transport> {
    let mut http_connector = HttpConnector::new();
    http_connector.set_connect_timeout(Some(CONNECT_TIMEOUT));
    http_connector.enforce_http(false);

    let connector = HttpsConnectorBuilder::new()
        .with_provider_and_webpki_roots(crypto_provider())
        .map_err(|error| ClientError::Tls(error.to_string()))?
        .https_or_http()
        .enable_http1()
        .enable_http2()
        .wrap_connector(http_connector);

    Ok(Client::builder(TokioExecutor::new()).build(connector))
}

/// Build a reusable plain-HTTP client.
///
/// # Errors
///
/// This build never fails; the result keeps the signature shared with the HTTPS build.
#[cfg(not(feature = "https"))]
pub fn build_client() -> Result<Transport> {
    let mut http_connector = HttpConnector::new();
    http_connector.set_connect_timeout(Some(CONNECT_TIMEOUT));

    Ok(Client::builder(TokioExecutor::new()).build(http_connector))
}

/// Return the process-shared transport for a registry host, creating it once.
///
/// # Errors
///
/// Returns an error when the transport for the host cannot be built.
pub fn for_host(host: &str) -> Result<Transport> {
    let transports = TRANSPORTS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut transports = transports.lock().unwrap_or_else(PoisonError::into_inner);

    if let Some(transport) = transports.get(host) {
        return Ok(transport.clone());
    }

    let transport = build_client()?;

    Ok(transports
        .entry(host.to_owned())
        .or_insert(transport)
        .clone())
}

// rustls deprecates the ring provider only for lacking post-quantum support, while ring is the provider the whole graph compiles.
#[cfg(feature = "https")]
#[expect(
    deprecated,
    reason = "ring is the graph-wide provider; rustls only deprecates it for lacking post-quantum support"
)]
fn crypto_provider() -> CryptoProvider {
    ring::default_provider()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "127.0.0.1:5901";
    const OTHER_HOST: &str = "127.0.0.1:5902";

    fn shared_transport_count(hosts: &[&str]) -> usize {
        TRANSPORTS.get().map_or(0, |transports| {
            let transports = transports.lock().unwrap_or_else(PoisonError::into_inner);
            hosts
                .iter()
                .filter(|host| transports.contains_key(**host))
                .count()
        })
    }

    #[test]
    fn for_host_reuses_one_transport_per_host() {
        // ARRANGE
        let before = shared_transport_count(&[HOST, OTHER_HOST]);
        let first = for_host(HOST).expect("first transport should build");
        let second = for_host(HOST).expect("second transport should build");

        // ACT
        let other = for_host(OTHER_HOST).expect("other transport should build");

        // ASSERT
        assert_eq!(shared_transport_count(&[HOST, OTHER_HOST]), before + 2);
        drop((first, second, other));
    }
}
