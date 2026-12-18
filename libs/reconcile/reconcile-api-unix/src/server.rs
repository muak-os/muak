//! HTTP/2 prior-knowledge server over a Unix socket.

use alloc::sync::Arc;
use core::convert::Infallible;
use std::path::Path;

use hyper::body::Incoming;
use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use reconcile_api::api::Api;
use tokio::net::{UnixListener, UnixStream};
use tokio::task::JoinSet;

use crate::handler;
use crate::response::Body;

/// HTTP/2 prior-knowledge server bound to a Unix socket.
pub struct Server {
    listener: UnixListener,
    api: Arc<Api>,
    connections: JoinSet<()>,
}

impl Server {
    /// Binds a Unix listener at `path` and prepares a server for the API service.
    ///
    /// # Errors
    ///
    /// Returns an error when the Unix socket cannot be bound.
    pub fn bind<P: AsRef<Path>>(path: P, api: Arc<Api>) -> std::io::Result<Self> {
        let listener = UnixListener::bind(path)?;

        Ok(Self {
            listener,
            api,
            connections: JoinSet::new(),
        })
    }

    /// Accepts connections forever and serves HTTP/2 requests on each one.
    ///
    /// Dropping the server aborts all accepted connections.
    ///
    /// # Errors
    ///
    /// Returns an error when accepting a connection fails for a non-transient reason.
    pub async fn serve(mut self) -> std::io::Result<()> {
        loop {
            self.accept_one().await?;
        }
    }

    async fn accept_one(&mut self) -> std::io::Result<()> {
        match self.listener.accept().await {
            Ok((stream, _addr)) => {
                self.connection(stream);

                Ok(())
            }
            Err(error) if transient(&error) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn connection(&mut self, stream: UnixStream) {
        spawn_connection(&mut self.connections, stream, Arc::clone(&self.api));
        while self.connections.try_join_next().is_some() {}
    }
}

fn spawn_connection(connections: &mut JoinSet<()>, stream: UnixStream, api: Arc<Api>) {
    connections.spawn(async move {
        let io = TokioIo::new(stream);
        let service = service_fn(move |request| service_request(Arc::clone(&api), request));
        let _result = http2::Builder::new(TokioExecutor::new())
            .serve_connection(io, service)
            .await;
    });
}

async fn service_request(
    api: Arc<Api>,
    request: Request<Incoming>,
) -> Result<Response<Body>, Infallible> {
    Ok(handler::handle(api, request).await)
}

fn transient(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::Interrupted | std::io::ErrorKind::ConnectionAborted
    )
}
