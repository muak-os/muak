//! HTTP/2 prior-knowledge transport over a Unix socket.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod client;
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
use reconcile_api::api::Api;
use reconcile_store::store::Store;
use tokio::net::{UnixListener, UnixStream};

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
