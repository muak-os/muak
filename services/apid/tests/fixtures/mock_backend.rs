//! Mock backend server fixture.

extern crate alloc;

use alloc::sync::Arc;
use core::future::Future;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::time::Duration;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use api::error::ApiError;
use api_http::body::Body;
use api_http::client::Client;
use hyper::body::Incoming;
use hyper::{Request, Response};
use tempfile::TempDir;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};

/// Mock backend server that listens on a UNIX socket.
pub(crate) struct MockBackend {
    socket_path: PathBuf,
    temp_dir: Option<TempDir>,
    connections: Arc<AtomicUsize>,
    shutdown: watch::Sender<bool>,
    handle: Option<JoinHandle<()>>,
}

impl MockBackend {
    /// Creates a new mock backend with the given async response handler.
    pub(crate) fn start<F, Fut>(handler: F) -> Result<Self>
    where
        F: Fn(Request<Incoming>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Response<Body>, ApiError>> + Send + 'static,
    {
        let temp_dir = TempDir::new().context("create mock temp dir")?;
        let socket_path = temp_dir.path().join("backend.sock");
        let mut backend = Self::start_at(socket_path, handler)?;
        backend.temp_dir = Some(temp_dir);

        Ok(backend)
    }

    /// Creates a new mock backend at an explicit socket path.
    pub(crate) fn start_at<F, Fut>(socket_path: PathBuf, handler: F) -> Result<Self>
    where
        F: Fn(Request<Incoming>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Response<Body>, ApiError>> + Send + 'static,
    {
        if socket_path.exists() {
            std::fs::remove_file(&socket_path).context("remove stale mock socket")?;
        }
        let listener = UnixListener::bind(&socket_path).context("bind mock socket")?;
        let connections = Arc::new(AtomicUsize::new(0));
        let (shutdown, shutdown_rx) = watch::channel(false);
        let counter = Arc::clone(&connections);
        let handle = tokio::spawn(accept_loop(
            listener,
            shutdown_rx,
            Arc::new(handler),
            counter,
        ));

        Ok(Self {
            socket_path,
            temp_dir: None,
            connections,
            shutdown,
            handle: Some(handle),
        })
    }

    /// Returns the UNIX socket path the backend listens on.
    #[must_use = "the test needs the path to reach the backend"]
    pub(crate) fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Returns how many client connections the backend has accepted.
    #[must_use = "tests assert pooling and reconnect behavior"]
    pub(crate) fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    /// Shuts down the mock backend and closes accepted connections.
    pub(crate) async fn shutdown(mut self) {
        let _sent = self.shutdown.send(true);

        if let Some(handle) = self.handle.take() {
            let _join_result = handle.await;
        }
    }
}

impl Drop for MockBackend {
    fn drop(&mut self) {
        let _sent = self.shutdown.send(true);
    }
}

async fn accept_loop<F, Fut>(
    listener: UnixListener,
    mut shutdown: watch::Receiver<bool>,
    handler: Arc<F>,
    connections: Arc<AtomicUsize>,
) where
    F: Fn(Request<Incoming>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Response<Body>, ApiError>> + Send + 'static,
{
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = shutdown.changed() => break,
            Some(result) = tasks.join_next(), if !tasks.is_empty() => {
                let _join_result = result;
            }
            accepted = listener.accept() => {
                let Ok((stream, _address)) = accepted else {
                    break;
                };
                connections.fetch_add(1, Ordering::SeqCst);
                let handler = Arc::clone(&handler);
                let child_shutdown = shutdown.clone();
                tasks.spawn(run_connection(stream, handler, child_shutdown));
            }
        }
    }
    tasks.abort_all();

    while tasks.join_next().await.is_some() {}
}

async fn run_connection<F, Fut>(
    stream: UnixStream,
    handler: Arc<F>,
    mut shutdown: watch::Receiver<bool>,
) where
    F: Fn(Request<Incoming>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Response<Body>, ApiError>> + Send + 'static,
{
    let service = move |request| {
        let handler = Arc::clone(&handler);

        async move { handler(request).await }
    };

    tokio::select! {
        _result = api_http::server::serve_connection(stream, service) => {}
        () = wait_for_shutdown(&mut shutdown) => {}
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

/// Connects a test client to the mock backend socket.
pub(crate) async fn connect(backend: &MockBackend) -> Result<Client> {
    api_http::client::connect_unix(backend.socket_path(), Duration::from_secs(1))
        .await
        .context("connect mock backend client")
}

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::log::Entries;
    use api::route::Method;
    use hyper::StatusCode;

    use super::*;

    fn ok_handler(_request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Entries { entries: vec![] },
        ))
    }

    #[tokio::test]
    async fn mock_backend_creates_socket_and_serves() {
        // ARRANGE
        let backend = MockBackend::start(ok_handler).expect("mock backend");
        let mut client = connect(&backend).await.expect("connect");

        // ACT
        let response = client
            .send(api_http::client::empty_request(Method::Get, "/v1/logs").expect("request"))
            .await;

        // ASSERT
        assert!(backend.socket_path().exists());
        let _response = response.expect("response");
        assert_eq!(backend.connections(), 1);
        backend.shutdown().await;
    }
}
