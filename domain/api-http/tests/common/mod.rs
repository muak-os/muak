#![cfg(test)]

//! Shared integration test fixtures for Unix-socket HTTP/2 servers.

use core::future::Future;
use core::time::Duration;
use std::path::{Path, PathBuf};

use api::error::ApiError;
use api_http::body::Body;
use api_http::client::Client;
use hyper::body::Incoming;
use hyper::{Request, Response};
use tempfile::TempDir;
use tokio::net::UnixListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

pub(crate) struct TestServer {
    path: PathBuf,
    _dir: TempDir,
    shutdown: Option<oneshot::Sender<()>>,
    handle: Option<JoinHandle<Result<(), ApiError>>>,
}

impl TestServer {
    pub(crate) async fn start<H, Fut>(handler: H) -> Self
    where
        H: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Result<Response<Body>, ApiError>> + Send + 'static,
    {
        Self::start_with(handler, |_message| {}).await
    }

    pub(crate) async fn start_with<H, Fut, E>(handler: H, on_error: E) -> Self
    where
        H: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Result<Response<Body>, ApiError>> + Send + 'static,
        E: Fn(&str) + Send + Sync + 'static,
    {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let path = dir.path().join("test.sock");
        let listener = UnixListener::bind(&path).expect("listener should bind");
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let shutdown = async move {
            let _shutdown_result = shutdown_rx.await;
        };
        let handle = tokio::spawn(api_http::server::serve_unix(
            listener, handler, shutdown, on_error,
        ));
        tokio::task::yield_now().await;

        Self {
            path,
            _dir: dir,
            shutdown: Some(shutdown_tx),
            handle: Some(handle),
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn trigger_shutdown(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _sent = shutdown.send(());
        }
    }

    pub(crate) async fn stop(mut self) -> Result<(), ApiError> {
        self.trigger_shutdown();

        self.wait_shutdown().await
    }

    pub(crate) async fn abort(mut self) {
        if let Some(handle) = self.handle.take() {
            handle.abort();
            let _result = handle.await;
        }
    }

    pub(crate) async fn wait_shutdown(mut self) -> Result<(), ApiError> {
        let Some(handle) = self.handle.take() else {
            return Ok(());
        };

        handle.await.expect("server task should finish")
    }
}

pub(crate) async fn connect(path: &Path) -> Client {
    api_http::client::connect_unix(path, Duration::from_secs(2))
        .await
        .expect("client should connect")
}
