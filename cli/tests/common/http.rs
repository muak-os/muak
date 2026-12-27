//! Shared mock HTTP/2 server fixture for CLI command tests.

#![cfg(test)]

use core::future::Future;
use core::time::Duration;
use std::path::{Path, PathBuf};

use api::error::ApiError;
use api_http::body::Body;
use api_http::client::Client;
use hyper::body::Incoming;
use hyper::{Request, Response};
use muakctl::client::connection::Connection;
use tempfile::TempDir;
use tokio::net::UnixListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::sleep;

/// Mock HTTP/2 API server listening on a temporary Unix socket.
pub struct MockHttpServer {
    _dir: TempDir,
    path: PathBuf,
    shutdown: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

impl MockHttpServer {
    /// Starts a mock server with the given handler.
    ///
    /// # Panics
    ///
    /// Panics when the temporary directory or socket cannot be created.
    pub fn start<H, Fut>(handler: H) -> Self
    where
        H: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Result<Response<Body>, ApiError>> + Send + 'static,
    {
        let dir = TempDir::new().expect("create mock server temp dir");
        let path = dir.path().join("api.sock");
        let listener = UnixListener::bind(&path).expect("bind mock API socket");
        let (shutdown, shutdown_rx) = oneshot::channel::<()>();
        let task = tokio::spawn(serve_mock(listener, handler, shutdown_rx));
        Self {
            _dir: dir,
            path,
            shutdown: Some(shutdown),
            task: Some(task),
        }
    }

    /// Connects a CLI connection once the mock server is listening.
    ///
    /// # Panics
    ///
    /// Panics when the mock server does not accept connections.
    pub async fn connect(&self) -> Connection {
        let client = connect_retry(&self.path)
            .await
            .unwrap_or_else(|| panic!("mock server did not bind {}", self.path.display()));

        Connection::client(client)
    }

    /// Shuts down the mock server and awaits its listener task.
    pub async fn shutdown(mut self) {
        if let Some(sender) = self.shutdown.take() {
            let _sent = sender.send(());
        }
        if let Some(task) = self.task.take() {
            let _joined = task.await;
        }
    }
}

impl Drop for MockHttpServer {
    fn drop(&mut self) {
        if let Some(sender) = self.shutdown.take() {
            let _sent = sender.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

async fn connect_retry(path: &Path) -> Option<Client> {
    for _ in 0_usize..100 {
        if let Ok(client) = api_http::client::connect_unix(path, Duration::from_millis(500)).await {
            return Some(client);
        }
        sleep(Duration::from_millis(10)).await;
    }
    None
}

async fn serve_mock<H, Fut>(listener: UnixListener, handler: H, shutdown_rx: oneshot::Receiver<()>)
where
    H: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<Response<Body>, ApiError>> + Send + 'static,
{
    let _result =
        api_http::server::serve_unix(listener, handler, wait_shutdown(shutdown_rx), |_message| {})
            .await;
}

async fn wait_shutdown(shutdown_rx: oneshot::Receiver<()>) {
    let _result = shutdown_rx.await;
}
