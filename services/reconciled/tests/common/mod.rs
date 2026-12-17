//! Minimal HTTP/2-over-Unix client and daemon fixture for reconciled integration tests.

#![cfg(test)]

extern crate alloc;

use alloc::sync::Arc;
use core::time::Duration;
use std::path::{Path, PathBuf};

use http_body_util::{BodyExt as _, Full};
use hyper::body::Bytes;
use hyper::client::conn::http2;
use hyper::{Request, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use reconcile_api_unix::Server;
use reconcile_core::meta::Timestamp;
use reconciled::{build_api, prepare_socket};
use serde_json::Value;
use tempfile::TempDir;
use tokio::net::UnixStream;
use tokio::task::JoinHandle;

/// Running daemon over a temporary socket with an absent resources file.
pub struct Daemon {
    socket: PathBuf,
    _dir: TempDir,
    handle: JoinHandle<std::io::Result<()>>,
}

impl Daemon {
    /// Starts the daemon serving an empty resource set.
    ///
    /// # Panics
    ///
    /// Panics when the temporary directory, socket or server cannot be prepared.
    #[must_use = "the daemon must be kept alive while serving"]
    pub fn start() -> Self {
        let dir = TempDir::new().unwrap();

        Self::spawn(dir, None)
    }

    /// Starts the daemon with `resources` written to its `resources.toml`.
    ///
    /// # Panics
    ///
    /// Panics when the temporary directory, resources, socket or server cannot be prepared.
    #[must_use = "the daemon must be kept alive while serving"]
    pub fn start_with(resources: &str) -> Self {
        let dir = TempDir::new().unwrap();

        Self::spawn(dir, Some(resources))
    }

    /// Returns the socket path the daemon listens on.
    #[must_use = "the test needs the socket path"]
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    fn spawn(dir: TempDir, resources: Option<&str>) -> Self {
        let resources_path = dir.path().join("resources.toml");
        if let Some(source) = resources {
            std::fs::write(&resources_path, source).unwrap();
        }
        let socket = dir.path().join("run/reconciled.sock");
        let api = build_api(&resources_path, fixed_clock).unwrap();
        prepare_socket(&socket).unwrap();
        let server = Server::bind(&socket, Arc::new(api)).unwrap();
        let handle = tokio::spawn(server.serve());

        Self {
            socket,
            _dir: dir,
            handle,
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

/// Collected HTTP response with status, content type and body bytes.
pub struct HttpResponse {
    /// Response status code.
    pub status: StatusCode,
    /// Response `content-type` header when present.
    pub content_type: Option<String>,
    /// Collected response body bytes.
    pub body: Bytes,
}

impl HttpResponse {
    /// Parses the collected body as JSON.
    ///
    /// # Panics
    ///
    /// Panics when the body is not valid JSON.
    #[must_use = "the parsed value must be asserted"]
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

/// Sends one request over a fresh HTTP/2 prior-knowledge connection to `socket`.
///
/// # Panics
///
/// Panics when the connection, handshake, request or body collection fails or times out.
pub async fn send(socket: &Path, method: &str, path: &str, body: Option<Vec<u8>>) -> HttpResponse {
    let stream = UnixStream::connect(socket).await.unwrap();
    let (mut sender, conn) = http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
        .await
        .unwrap();
    let conn_handle = tokio::spawn(async move {
        let _result = conn.await;
    });
    let mut builder = Request::builder()
        .method(method)
        .uri(format!("http://localhost{path}"));
    let payload = body.unwrap_or_default();
    if !payload.is_empty() {
        builder = builder.header(hyper::header::CONTENT_TYPE, "application/json");
    }
    let request = builder.body(Full::new(Bytes::from(payload))).unwrap();
    let response = tokio::time::timeout(Duration::from_secs(5), sender.send_request(request))
        .await
        .expect("request timed out")
        .unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(hyper::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body = tokio::time::timeout(Duration::from_secs(5), response.into_body().collect())
        .await
        .expect("response body timed out")
        .unwrap()
        .to_bytes();
    conn_handle.abort();

    HttpResponse {
        status,
        content_type,
        body,
    }
}

const fn fixed_clock() -> Timestamp {
    Timestamp::new(7)
}
