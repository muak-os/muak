//! HTTP/2 server connection handling.

extern crate alloc;

use alloc::sync::Arc;
use core::net::SocketAddr;

use api_http::server;
use tls_server::server::Stream;

use crate::handler;
use crate::proxy::BackendPool;

/// Serves a TLS-wrapped HTTP/2 connection for migrated JSON and legacy gRPC paths.
pub async fn serve_tls_connection(
    pool: Arc<BackendPool>,
    tls_stream: Stream,
    peer_addr: SocketAddr,
    maintenance_mode: bool,
    auth: Option<config::auth::State>,
) {
    let client_fingerprint: Option<Arc<str>> = tls_stream.client_fingerprint().map(Arc::from);
    let server = move |request| {
        let pool = Arc::clone(&pool);
        let fingerprint = client_fingerprint.clone();
        let auth = auth.clone();

        async move {
            handler::handle_request_with_auth(
                &pool,
                request,
                fingerprint,
                maintenance_mode,
                auth.as_ref(),
            )
            .await
        }
    };

    if let Err(error) = server::serve_connection(tls_stream, server).await {
        kmsg::error!("Connection error from {peer_addr}: {}", error.message());
    }
}
