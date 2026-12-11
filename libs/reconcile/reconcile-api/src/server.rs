//! HTTP/2 server over a Unix socket.

extern crate alloc;

use alloc::sync::Arc;
use core::convert::Infallible;
use core::fmt;
use std::io::ErrorKind;
use std::path::Path;

use hyper::Request;
use hyper::body::Incoming;
use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use reconcile_store::store::Store;
use tokio::net::{UnixListener, UnixStream};

use crate::transport::Api;

/// Failure returned while serving the API.
#[derive(Debug)]
pub enum ServeError {
    /// The socket could not be bound or accepted on.
    Io(std::io::Error),
}

impl fmt::Display for ServeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Io(ref error) => write!(f, "socket failure: {error}"),
        }
    }
}

impl core::error::Error for ServeError {}

/// Serves the API on a Unix socket until the task is aborted.
///
/// The caller must create the socket directory with restrictive permissions
/// (for example `0700`) and own the socket.
///
/// # Errors
///
/// Returns [`ServeError::Io`] when the socket cannot be bound or accepted on.
/// Per-connection failures are ignored.
pub async fn serve<S: Store + Send + 'static>(
    socket_path: &Path,
    api: Arc<Api<S>>,
) -> Result<(), ServeError> {
    let _stale: std::io::Result<()> = std::fs::remove_file(socket_path);
    let listener = UnixListener::bind(socket_path).map_err(ServeError::Io)?;

    loop {
        let (stream, _address) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::Interrupted | ErrorKind::ConnectionAborted
                ) =>
            {
                continue;
            }
            Err(error) => return Err(ServeError::Io(error)),
        };
        let api = Arc::clone(&api);

        tokio::spawn(async move {
            let _outcome = connection(stream, api).await;
        });
    }
}

async fn connection<S: Store + Send + 'static>(stream: UnixStream, api: Arc<Api<S>>) {
    let service = service_fn(move |request: Request<Incoming>| {
        let api = Arc::clone(&api);

        async move { Ok::<_, Infallible>(api.handle(request).await) }
    });
    let connection =
        http2::Builder::new(TokioExecutor::new()).serve_connection(TokioIo::new(stream), service);

    let _outcome: Result<(), hyper::Error> = connection.await;
}
