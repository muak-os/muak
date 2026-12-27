//! Reusable TLS server acceptor with mTLS client certificate extraction.

extern crate alloc;

pub mod server;

use alloc::sync::Arc;

use rustls::crypto::{CryptoProvider, ring};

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
