//! HTTP/2 server connection handling.

extern crate alloc;

use alloc::sync::Arc;
use core::net::SocketAddr;

use api::error::ApiError;
use api_http::body::Body;
use config::auth::State;
use hyper::body::Incoming;
use hyper::{Request, Response};
use tls_server::server::{Acceptor, Stream};
use tokio::net::TcpStream;
use tokio::sync::watch;

use crate::handler;
use crate::proxy::BackendPool;

/// Shared state used by every proxied gateway request.
pub(crate) struct Gateway {
    pool: Arc<BackendPool>,
    maintenance_mode: bool,
    auth: Option<State>,
}

impl Gateway {
    /// Bundles the backend pool, maintenance mode, and optional injected auth state.
    #[must_use = "dropping it discards the gateway state"]
    pub(crate) const fn new(
        pool: Arc<BackendPool>,
        maintenance_mode: bool,
        auth: Option<State>,
    ) -> Self {
        Self {
            pool,
            maintenance_mode,
            auth,
        }
    }

    /// Handles an incoming API request through the gateway.
    ///
    /// # Errors
    ///
    /// Returns an API error for unknown routes, failed authorization, or an
    /// unavailable backend.
    pub(crate) async fn handle(
        &self,
        req: Request<Incoming>,
        client_fingerprint: Option<Arc<str>>,
    ) -> Result<Response<Body>, ApiError> {
        handler::handle_request_with_auth(
            &self.pool,
            req,
            client_fingerprint,
            self.maintenance_mode,
            self.auth.as_ref(),
        )
        .await
    }
}

/// Serves a TLS-wrapped HTTP/2 JSON connection until it closes or shutdown triggers.
pub(crate) async fn serve_tls_connection(
    gateway: Arc<Gateway>,
    tls_stream: Stream,
    peer_addr: SocketAddr,
    mut shutdown: watch::Receiver<bool>,
) {
    let client_fingerprint: Option<Arc<str>> = tls_stream.client_fingerprint().map(Arc::from);
    let server = move |request| {
        let gateway = Arc::clone(&gateway);
        let fingerprint = client_fingerprint.clone();

        async move { gateway.handle(request, fingerprint).await }
    };

    if let Err(error) = api_http::server::serve_connection_with_shutdown(
        tls_stream,
        server,
        wait_for_shutdown(&mut shutdown),
    )
    .await
    {
        kmsg::error!("Connection error from {peer_addr}: {}", error.message());
    }
}

/// Completes the TLS handshake and serves a connection for one accepted TCP stream.
pub(crate) async fn handle_connection(
    gateway: Arc<Gateway>,
    acceptor: Acceptor,
    stream: TcpStream,
    peer_addr: SocketAddr,
    mut shutdown: watch::Receiver<bool>,
) {
    let accepted = tokio::select! {
        biased;
        () = wait_for_shutdown(&mut shutdown) => return,
        result = acceptor.accept(stream) => result,
    };

    match accepted {
        Ok(tls_stream) => {
            serve_tls_connection(gateway, tls_stream, peer_addr, shutdown).await;
        }
        Err(error) => {
            kmsg::warn!("TLS handshake failed from {peer_addr}: {error}");
        }
    }
}

async fn wait_for_shutdown(shutdown: &mut watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow_and_update() {
            return;
        }

        if shutdown.changed().await.is_err() {
            return;
        }
    }
}
