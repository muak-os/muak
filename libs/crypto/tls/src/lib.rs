//! Shared TLS, mTLS, and TOFU policy for Muak clients and servers.

extern crate alloc;

pub mod client;
pub mod server;
pub mod tofu;

use alloc::sync::Arc;

use rustls::crypto::{CryptoProvider, ring};

// ALPN protocol advertised by both client and server configs.
const ALPN_H2: &[u8] = b"h2";

/// Checks if an error or any of its causes indicates a TLS failure.
///
/// Returns `false` for network and transport failures such as connection
/// refusal.
#[must_use = "callers must branch on the error kind"]
pub(crate) fn is_tls_error(error: &(dyn core::error::Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(cause) = current {
        let message = cause.to_string().to_lowercase();
        if message.contains("certificate")
            || message.contains("handshake")
            || message.contains("tls")
            || message.contains("ssl")
            || message.contains("unknownca")
            || message.contains("unknown ca")
        {
            return true;
        }
        current = cause.source();
    }
    false
}

/// Returns the workspace-wide rustls crypto provider.
#[must_use = "the provider must be supplied to rustls config builders"]
// rustls deprecates the ring provider only for lacking post-quantum support, while ring is the provider the whole graph compiles.
#[expect(
    deprecated,
    reason = "ring is the graph-wide provider; rustls only deprecates it for lacking post-quantum support"
)]
pub(crate) fn crypto_provider() -> Arc<CryptoProvider> {
    Arc::new(ring::default_provider())
}
