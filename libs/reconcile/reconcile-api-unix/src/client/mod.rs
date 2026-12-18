//! HTTP/2 prior-knowledge client over a Unix socket.

mod line;
mod request;

use std::path::PathBuf;

use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Frame, Incoming};
use hyper::client::conn::http2;
use hyper::{Method, Request};
use hyper_util::rt::{TokioExecutor, TokioIo};
use line::{extract, extract_tail};
use request::{JSON_CONTENT_TYPE, build_request, parse_uri, response_content_type};
use serde_json::Value;
use tokio::net::UnixStream;
use tokio::task::JoinHandle;

/// HTTP/2 prior-knowledge client connected to a Unix socket.
pub struct Client {
    sender: http2::SendRequest<Full<Bytes>>,
    task: JoinHandle<()>,
    path: PathBuf,
}

impl Client {
    /// Connects to the Unix socket at `path` and performs the HTTP/2 prior-knowledge handshake.
    ///
    /// # Errors
    ///
    /// Returns an error when the socket cannot be connected or the HTTP/2 handshake fails.
    pub async fn connect<P: AsRef<std::path::Path>>(path: P) -> std::io::Result<Self> {
        let path = path.as_ref();
        let stream = UnixStream::connect(path).await.map_err(|error| {
            std::io::Error::new(
                error.kind(),
                format!("failed to connect to {}: {error}", path.display()),
            )
        })?;
        let io = TokioIo::new(stream);
        let (sender, connection) =
            http2::handshake(TokioExecutor::new(), io)
                .await
                .map_err(|error| {
                    std::io::Error::other(format!(
                        "failed to perform HTTP/2 handshake on {}: {error}",
                        path.display()
                    ))
                })?;
        let task = tokio::spawn(async move {
            let _result = connection.await;
        });

        Ok(Self {
            sender,
            task,
            path: path.to_path_buf(),
        })
    }

    /// Sends one JSON request and collects the full response.
    ///
    /// Sends `application/json` as the content type only when `body` is `Some`;
    /// when `body` is `None`, no content-type header is sent.
    ///
    /// # Errors
    ///
    /// Returns an error when the method or path is invalid, or when the request or response body fails.
    pub async fn request(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> std::io::Result<Response> {
        let content_type = body.map(|_| JSON_CONTENT_TYPE);

        self.request_with_content_type(method, path, content_type, body)
            .await
    }

    /// Sends one request with an optional explicit content type and collects the full response.
    ///
    /// `content_type` is applied only when `body` is `Some`; when `body` is `None`,
    /// no content-type header is sent and `content_type` is ignored.
    ///
    /// # Errors
    ///
    /// Returns an error when the method or path is invalid, when `body` is present and
    /// the content type header is invalid, or when the request or response body fails.
    pub async fn request_with_content_type(
        &mut self,
        method: &str,
        path: &str,
        content_type: Option<&str>,
        body: Option<&[u8]>,
    ) -> std::io::Result<Response> {
        let request = build_request(method, path, content_type, body)?;
        let response = self.send(request).await?;
        let status = response.status().as_u16();
        let content_type = response_content_type(response.headers());
        let body = response
            .into_body()
            .collect()
            .await
            .map_err(|error| self.error("failed to read response body from", error))?
            .to_bytes()
            .to_vec();

        Ok(Response {
            status,
            content_type,
            body,
        })
    }

    /// Sends a GET request and returns its status, content type and line stream.
    ///
    /// # Errors
    ///
    /// Returns an error when the path is invalid or when the request fails.
    pub async fn stream(&mut self, path: &str) -> std::io::Result<StreamResponse> {
        let uri = parse_uri(path)?;
        let mut request = Request::new(Full::new(Bytes::new()));
        *request.method_mut() = Method::GET;
        *request.uri_mut() = uri;
        let response = self.send(request).await?;
        let status = response.status().as_u16();
        let content_type = response_content_type(response.headers());
        let lines = LineStream::new(response.into_body(), self.path.clone());

        Ok(StreamResponse {
            status,
            content_type,
            lines,
        })
    }

    async fn send(
        &mut self,
        request: Request<Full<Bytes>>,
    ) -> std::io::Result<hyper::Response<Incoming>> {
        self.sender
            .ready()
            .await
            .map_err(|error| self.error("failed to ready connection to", error))?;

        self.sender
            .send_request(request)
            .await
            .map_err(|error| self.error("failed to send request to", error))
    }

    fn error(&self, action: &str, error: impl core::fmt::Display) -> std::io::Error {
        std::io::Error::other(format!("{action} {}: {error}", self.path.display()))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Collected HTTP response returned by [`Client::request`].
pub struct Response {
    /// HTTP status code.
    pub status: u16,
    /// `content-type` header value when present.
    pub content_type: Option<String>,
    /// Collected response body bytes.
    pub body: Vec<u8>,
}

impl Response {
    /// Returns whether the status code is in the 2xx range.
    #[must_use = "the status result must be checked"]
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Parses the response body as JSON.
    ///
    /// # Errors
    ///
    /// Returns an error when the body is not valid JSON.
    pub fn json(&self) -> std::io::Result<Value> {
        serde_json::from_slice(&self.body)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }
}

/// Streaming HTTP response returned by [`Client::stream`].
pub struct StreamResponse {
    /// HTTP status code.
    pub status: u16,
    /// `content-type` header value when present.
    pub content_type: Option<String>,
    /// Incremental line reader over the response body.
    pub lines: LineStream,
}

/// Incremental line reader over a streaming HTTP response body.
pub struct LineStream {
    body: Incoming,
    buffer: Vec<u8>,
    eof: bool,
    path: PathBuf,
}

impl LineStream {
    /// Reads the next line, returning `None` at end of stream.
    ///
    /// # Errors
    ///
    /// Returns an error when a body frame fails or a line is not valid UTF-8.
    pub async fn next_line(&mut self) -> std::io::Result<Option<String>> {
        let mut poll = self.poll_line().await?;
        while matches!(poll, LinePoll::More) {
            poll = self.poll_line().await?;
        }

        Ok(match poll {
            LinePoll::Line(line) => Some(line),
            LinePoll::End | LinePoll::More => None,
        })
    }

    const fn new(body: Incoming, path: PathBuf) -> Self {
        Self {
            body,
            buffer: Vec::new(),
            eof: false,
            path,
        }
    }

    async fn poll_line(&mut self) -> std::io::Result<LinePoll> {
        if let Some(line) = extract(&mut self.buffer)? {
            return Ok(LinePoll::Line(line));
        }
        if self.eof {
            return Ok(extract_tail(&mut self.buffer)?.map_or(LinePoll::End, LinePoll::Line));
        }
        match self.body.frame().await {
            Some(Ok(frame)) => self.push_data(frame),
            Some(Err(error)) => return Err(self.frame_error(&error)),
            None => self.eof = true,
        }

        Ok(LinePoll::More)
    }

    fn push_data(&mut self, frame: Frame<Bytes>) {
        let Ok(data) = frame.into_data() else {
            return;
        };

        self.buffer.extend_from_slice(&data);
    }

    fn frame_error(&self, error: &impl core::fmt::Display) -> std::io::Error {
        std::io::Error::other(format!(
            "failed to read response body from {}: {error}",
            self.path.display()
        ))
    }
}

enum LinePoll {
    Line(String),
    End,
    More,
}
