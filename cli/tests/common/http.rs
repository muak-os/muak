//! Shared mock HTTP/2 server fixture for CLI command tests.

use core::future::Future;
use core::time::Duration;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use api::error::ApiError;
use api_http::body::Body;
use api_http::client::Client;
use hyper::body::Incoming;
use hyper::{Request, Response};
use tempfile::TempDir;
use tokio::net::UnixListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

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
    /// # Errors
    ///
    /// Returns an error when the temporary directory or socket cannot be created.
    pub fn start<H, Fut>(handler: H) -> Result<Self>
    where
        H: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = core::result::Result<Response<Body>, ApiError>> + Send + 'static,
    {
        let dir = TempDir::new()?;
        let path = dir.path().join("api.sock");
        let listener = UnixListener::bind(&path)?;
        let (shutdown, shutdown_rx) = oneshot::channel::<()>();
        let task = tokio::spawn(serve_mock(listener, handler, shutdown_rx));

        Ok(Self {
            _dir: dir,
            path,
            shutdown: Some(shutdown),
            task: Some(task),
        })
    }

    /// Connects an HTTP/2 client once the mock server is listening.
    ///
    /// # Errors
    ///
    /// Returns an error when the mock server does not accept connections.
    pub async fn connect(&self) -> Result<Client> {
        connect_retry(&self.path).await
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

async fn connect_retry(path: &Path) -> Result<Client> {
    for _ in 0_usize..100 {
        if let Ok(client) = api_http::client::connect_unix(path, Duration::from_millis(500)).await {
            return Ok(client);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    bail!("mock server did not bind {}", path.display())
}

async fn serve_mock<H, Fut>(listener: UnixListener, handler: H, shutdown_rx: oneshot::Receiver<()>)
where
    H: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = core::result::Result<Response<Body>, ApiError>> + Send + 'static,
{
    let _result =
        api_http::server::serve_unix(listener, handler, wait_shutdown(shutdown_rx), |_message| {})
            .await;
}

async fn wait_shutdown(shutdown_rx: oneshot::Receiver<()>) {
    let _result = shutdown_rx.await;
}
