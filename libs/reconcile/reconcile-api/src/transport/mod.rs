//! HTTP/2 prior-knowledge transport over a Unix socket.
//!
//! Routes are strict literal paths: `/apis`, `/apply`,
//! `/apis/{api_version}/{plural}` (list or `watch=1&from=N`),
//! `/apis/{api_version}/{plural}/{name}` (get or delete) and
//! `/apis/{api_version}/{plural}/{name}/status` (update status).
//! Unknown paths return 404 and wrong methods on a known path return 405, both
//! with the JSON error envelope; finalizer routes are intentionally absent.
//!
//! Defaults from [`crate::api::Limits`] and [`crate::api::WatchPolicy`]: body
//! limit 1 MiB, list limit cap 1000, watch heartbeat 30 s, watch max lifetime
//! 30 min.

mod handler;
mod http;
mod query;
mod route;
mod stream;

use alloc::sync::Arc;
use core::convert::Infallible;
use std::io;
use std::path::Path;

use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use reconcile_store::store::Store;
use tokio::net::{UnixListener, UnixStream};

use crate::api::Api;

/// HTTP/2 server bound to a Unix socket and serving one [`Api`].
pub struct Server<S> {
    listener: UnixListener,
    api: Arc<Api<S>>,
}

impl<S: Store + Send + 'static> Server<S> {
    /// Binds the Unix socket at `path` and prepares to serve `api`.
    ///
    /// # Errors
    ///
    /// Returns the bind error when the socket path cannot be bound.
    pub fn bind<P: AsRef<Path>>(path: P, api: Arc<Api<S>>) -> io::Result<Self> {
        let listener = UnixListener::bind(path)?;

        Ok(Self { listener, api })
    }

    /// Accepts connections and serves HTTP/2 prior-knowledge requests on each one.
    ///
    /// # Errors
    ///
    /// Returns the accept error for any error other than an interrupted or aborted connection.
    pub async fn serve(self) -> io::Result<()> {
        loop {
            let (stream, _addr) = match self.listener.accept().await {
                Ok(accepted) => accepted,
                Err(error) if is_transient_accept(&error) => continue,
                Err(error) => return Err(error),
            };
            tokio::spawn(serve_connection(stream, Arc::clone(&self.api)));
        }
    }
}

fn is_transient_accept(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted
    )
}

async fn serve_connection<S: Store + Send + 'static>(stream: UnixStream, api: Arc<Api<S>>) {
    let io = TokioIo::new(stream);
    let service = service_fn(move |request| {
        let api = Arc::clone(&api);
        async move { Ok::<_, Infallible>(handler::handle(api, request).await) }
    });
    let _result = http2::Builder::new(TokioExecutor::new())
        .serve_connection(io, service)
        .await;
}
