//! HTTP/2 server connection and Unix listener helpers.

use core::convert::Infallible;
use core::future::{Future, pending};

use api::error::Error;
use hyper::body::Incoming;
use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::unix::SocketAddr;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinError, JoinSet};

use crate::Body;

/// Serves one HTTP/2 connection with a JSON-capable handler.
///
/// # Errors
///
/// Returns an internal error when the HTTP/2 connection fails.
pub async fn serve_connection<T, H, Fut>(io: T, handler: H) -> Result<(), Error>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    H: Fn(Request<Incoming>) -> Fut + Clone + Send + 'static,
    Fut: Future<Output = Result<Response<Body>, Error>> + Send + 'static,
{
    serve_connection_with_shutdown(io, handler, pending()).await
}

/// Accepts Unix socket connections until shutdown and drains them on exit.
///
/// # Errors
///
/// Returns an internal error when the listener fails fatally.
pub async fn serve_unix<H, Fut, S, E>(
    listener: UnixListener,
    handler: H,
    shutdown: S,
    on_error: E,
) -> Result<(), Error>
where
    H: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<Response<Body>, Error>> + Send + 'static,
    S: Future<Output = ()> + Send + 'static,
    E: Fn(&str) + Send + Sync + 'static,
{
    tokio::pin!(shutdown);
    let (error_tx, mut error_rx) = mpsc::unbounded_channel::<String>();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let mut connections = JoinSet::new();
    let mut fatal = None;

    loop {
        tokio::select! {
            biased;
            () = &mut shutdown => break,
            Some(message) = error_rx.recv() => on_error(&message),
            result = connections.join_next(), if !connections.is_empty() => {
                report_join(result, &on_error);
            }
            accept = listener.accept() => {
                if let Err(error) = handle_accept(
                    accept,
                    &handler,
                    &mut connections,
                    &shutdown_rx,
                    &error_tx,
                    &on_error,
                ) {
                    fatal = Some(error);
                    break;
                }
            }
        }
    }

    let _sent = shutdown_tx.send(true);
    drop(shutdown_tx);
    drop(error_tx);
    while let Some(result) = connections.join_next().await {
        report_join(Some(result), &on_error);
    }
    while let Ok(message) = error_rx.try_recv() {
        on_error(&message);
    }
    match fatal {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

async fn serve_connection_with_shutdown<T, H, Fut, S>(
    io: T,
    handler: H,
    shutdown: S,
) -> Result<(), Error>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    H: Fn(Request<Incoming>) -> Fut + Clone + Send + 'static,
    Fut: Future<Output = Result<Response<Body>, Error>> + Send + 'static,
    S: Future<Output = ()>,
{
    let service = service_fn(move |request| {
        let handler = handler.clone();
        async move {
            let response = match handler(request).await {
                Ok(response) => response,
                Err(error) => crate::error::response(&error),
            };
            Ok::<_, Infallible>(response)
        }
    });

    let connection =
        http2::Builder::new(TokioExecutor::new()).serve_connection(TokioIo::new(io), service);
    tokio::pin!(connection);
    tokio::pin!(shutdown);
    let result = tokio::select! {
        result = &mut connection => result,
        () = &mut shutdown => {
            connection.as_mut().graceful_shutdown();
            connection.await
        }
    };
    result.map_err(|error| Error::internal(format!("HTTP/2 connection failed: {error}")))
}

fn handle_accept<H, Fut, E>(
    accept: std::io::Result<(UnixStream, SocketAddr)>,
    handler: &H,
    connections: &mut JoinSet<()>,
    shutdown: &watch::Receiver<bool>,
    error_tx: &UnboundedSender<String>,
    on_error: &E,
) -> Result<(), Error>
where
    H: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<Response<Body>, Error>> + Send + 'static,
    E: Fn(&str) + Send + Sync + 'static,
{
    match accept {
        Ok((stream, _address)) => {
            connections.spawn(run_connection(
                stream,
                handler.clone(),
                error_tx.clone(),
                shutdown.clone(),
            ));
            Ok(())
        }
        Err(error) => {
            let message = format!("accept failed: {error}");
            on_error(&message);
            if error.kind() == std::io::ErrorKind::InvalidInput {
                return Err(Error::internal(message));
            }
            Ok(())
        }
    }
}

async fn run_connection<H, Fut>(
    stream: UnixStream,
    handler: H,
    error_tx: UnboundedSender<String>,
    shutdown: watch::Receiver<bool>,
) where
    H: Fn(Request<Incoming>) -> Fut + Clone + Send + 'static,
    Fut: Future<Output = Result<Response<Body>, Error>> + Send + 'static,
{
    let result = serve_connection_with_shutdown(stream, handler, wait_for_shutdown(shutdown)).await;
    if let Err(error) = result {
        let _sent = error_tx.send(format!("connection failed: {error}"));
    }
}

async fn wait_for_shutdown(mut shutdown: watch::Receiver<bool>) {
    loop {
        let requested = *shutdown.borrow_and_update();
        if requested {
            return;
        }
        if shutdown.changed().await.is_err() {
            return;
        }
    }
}

fn report_join<E: Fn(&str)>(result: Option<Result<(), JoinError>>, on_error: &E) {
    if let Some(Err(error)) = result {
        on_error(&format!("connection task failed: {error}"));
    }
}
