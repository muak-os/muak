//! HTTP/2 server connection handling.

extern crate alloc;

use alloc::sync::Arc;
use core::net::SocketAddr;

use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use tls_server::server::Stream;

use crate::handler;
use crate::proxy::BackendPool;

/// Serves a TLS-wrapped connection.
pub async fn serve_tls_connection(
    pool: Arc<BackendPool>,
    tls_stream: Stream,
    peer_addr: SocketAddr,
    maintenance_mode: bool,
) {
    let client_fingerprint: Option<Arc<str>> = tls_stream.client_fingerprint().map(Arc::from);
    let io = TokioIo::new(tls_stream);

    let service = service_fn(move |req| {
        let fingerprint = client_fingerprint.clone();
        let pool = Arc::clone(&pool);

        async move { handler::handle_request(&pool, req, fingerprint, maintenance_mode).await }
    });

    let conn = http2::Builder::new(TokioExecutor::new()).serve_connection(io, service);

    if let Err(e) = conn.await {
        eprintln!("Connection error from {peer_addr}: {e}");
    }
}
