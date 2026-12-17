//! Client helper for calling the resource API over a Unix socket.

use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http2;
use hyper::header::{CONTENT_TYPE, HeaderMap};
use hyper::{Method, Request, Uri};
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::net::UnixStream;
use tokio::task::JoinHandle;

/// HTTP/2 prior-knowledge client connected to one Unix socket.
pub struct Client {
    sender: http2::SendRequest<Full<Bytes>>,
    connection: JoinHandle<()>,
    path: PathBuf,
}

impl Client {
    /// Connects to the Unix socket at `path` and completes the HTTP/2 handshake.
    ///
    /// # Errors
    ///
    /// Returns the connect, handshake or connection driver error.
    pub async fn connect<P: AsRef<Path>>(path: P) -> std::io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        let stream = UnixStream::connect(&path).await?;
        let (sender, connection) = http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .map_err(Error::other)?;
        let handle = tokio::spawn(async move {
            let _result = connection.await;
        });

        Ok(Self {
            sender,
            connection: handle,
            path,
        })
    }

    /// Sends one HTTP request and collects the full response body.
    ///
    /// # Errors
    ///
    /// Returns [`std::io::ErrorKind::InvalidInput`] for an invalid method or a path that does not
    /// start with `/`, and the transport or body read error including the socket path otherwise.
    pub async fn request(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> std::io::Result<Response> {
        let request = build_request(method, path, body)?;
        let response = self
            .sender
            .send_request(request)
            .await
            .map_err(|error| transport_error(&self.path, error))?;
        let (parts, body) = response.into_parts();
        let collected = body.collect().await;
        let collected = collected.map_err(|error| transport_error(&self.path, error))?;
        let bytes = collected.to_bytes().to_vec();

        Ok(Response {
            status: parts.status.as_u16(),
            content_type: content_type(&parts.headers),
            body: bytes,
        })
    }

    /// Sends a `GET` request and returns the response with a streaming line body.
    ///
    /// # Errors
    ///
    /// Returns [`std::io::ErrorKind::InvalidInput`] for an invalid path that does not start with
    /// `/`, and the transport or socket error including the socket path otherwise.
    pub async fn stream(&mut self, path: &str) -> std::io::Result<StreamResponse> {
        let request = build_request("GET", path, None)?;
        let response = self
            .sender
            .send_request(request)
            .await
            .map_err(|error| transport_error(&self.path, error))?;
        let (parts, body) = response.into_parts();

        Ok(StreamResponse {
            status: parts.status.as_u16(),
            content_type: content_type(&parts.headers),
            lines: LineStream {
                body,
                buffer: Vec::new(),
                eof: false,
                path: self.path.clone(),
            },
        })
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.connection.abort();
    }
}

/// Fully collected HTTP response.
pub struct Response {
    /// HTTP status code.
    pub status: u16,
    /// `content-type` header value when present and valid UTF-8.
    pub content_type: Option<String>,
    /// Raw response body bytes.
    pub body: Vec<u8>,
}

impl Response {
    /// Returns whether the status code is in the `200..300` range.
    #[must_use = "callers need the success flag"]
    pub const fn is_success(&self) -> bool {
        matches!(self.status, 200..300)
    }

    /// Parses the response body as JSON.
    ///
    /// # Errors
    ///
    /// Returns [`std::io::ErrorKind::InvalidData`] when the body is not valid JSON.
    pub fn json(&self) -> std::io::Result<serde_json::Value> {
        serde_json::from_slice(&self.body)
            .map_err(|error| Error::new(ErrorKind::InvalidData, error))
    }
}

/// Streaming HTTP response whose body is read line by line.
pub struct StreamResponse {
    /// HTTP status code.
    pub status: u16,
    /// `content-type` header value when present and valid UTF-8.
    pub content_type: Option<String>,
    /// Line reader over the response body.
    pub lines: LineStream,
}

/// Incremental UTF-8 line reader over a streaming response body.
pub struct LineStream {
    body: Incoming,
    buffer: Vec<u8>,
    eof: bool,
    path: PathBuf,
}

enum Next {
    Line(String),
    Eof,
    Pending,
}

impl LineStream {
    /// Reads the next line, or `None` once the stream reached end of file.
    ///
    /// # Errors
    ///
    /// Returns [`std::io::ErrorKind::InvalidData`] for a non UTF-8 line, and the body frame error
    /// including the socket path otherwise.
    pub async fn next_line(&mut self) -> std::io::Result<Option<String>> {
        loop {
            match self.step().await? {
                Next::Line(line) => return Ok(Some(line)),
                Next::Eof => return extract_rest(&mut self.buffer),
                Next::Pending => (),
            }
        }
    }

    async fn step(&mut self) -> std::io::Result<Next> {
        if let Some(line) = extract_line(&mut self.buffer)? {
            return Ok(Next::Line(line));
        }
        if self.eof {
            return Ok(Next::Eof);
        }
        self.fill().await?;

        Ok(Next::Pending)
    }

    async fn fill(&mut self) -> std::io::Result<()> {
        let Some(frame) = self.body.frame().await else {
            self.eof = true;
            return Ok(());
        };
        let frame = frame.map_err(|error| transport_error(&self.path, error))?;
        let Ok(data) = frame.into_data() else {
            return Ok(());
        };
        self.buffer.extend_from_slice(&data);

        Ok(())
    }
}

fn extract_line(buffer: &mut Vec<u8>) -> std::io::Result<Option<String>> {
    let Some(position) = buffer.iter().position(|byte| *byte == b'\n') else {
        return Ok(None);
    };
    let mut line: Vec<u8> = buffer.drain(..=position).collect();
    line.pop();
    if line.last() == Some(&b'\r') {
        line.pop();
    }

    decode(line).map(Some)
}

fn extract_rest(buffer: &mut Vec<u8>) -> std::io::Result<Option<String>> {
    if buffer.is_empty() {
        return Ok(None);
    }

    decode(core::mem::take(buffer)).map(Some)
}

fn decode(bytes: Vec<u8>) -> std::io::Result<String> {
    String::from_utf8(bytes).map_err(|error| Error::new(ErrorKind::InvalidData, error))
}

fn transport_error(path: &Path, error: impl core::fmt::Display) -> Error {
    Error::other(format!("socket {}: {error}", path.display()))
}

fn build_request(
    method: &str,
    path: &str,
    body: Option<&[u8]>,
) -> std::io::Result<Request<Full<Bytes>>> {
    if !path.starts_with('/') {
        let message = format!("request path must start with '/': {path}");

        return Err(Error::new(ErrorKind::InvalidInput, message));
    }
    let method = Method::from_bytes(method.as_bytes())
        .map_err(|error| Error::new(ErrorKind::InvalidInput, error))?;
    let uri = format!("http://localhost{path}")
        .parse::<Uri>()
        .map_err(|error| Error::new(ErrorKind::InvalidInput, error))?;
    let mut builder = Request::builder().method(method).uri(uri);
    let payload = match body {
        Some(bytes) => {
            builder = builder.header(CONTENT_TYPE, "application/json");

            Bytes::copy_from_slice(bytes)
        }
        None => Bytes::new(),
    };

    builder.body(Full::new(payload)).map_err(Error::other)
}

fn content_type(headers: &HeaderMap) -> Option<String> {
    let value = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok());

    value.map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;

    use super::{extract_line, extract_rest};

    #[test]
    fn extract_line_strips_lf_and_crlf() {
        // ARRANGE
        let mut buffer = b"first\r\nsecond\n".to_vec();

        // ACT
        let first = extract_line(&mut buffer).unwrap();
        let second = extract_line(&mut buffer).unwrap();
        let done = extract_line(&mut buffer).unwrap();

        // ASSERT
        assert_eq!(first.as_deref(), Some("first"));
        assert_eq!(second.as_deref(), Some("second"));
        assert!(done.is_none());
    }

    #[test]
    fn extract_line_waits_for_split_multibyte_utf8() {
        // ARRANGE
        let mut buffer = b"muak\xc3".to_vec();

        // ACT
        let pending = extract_line(&mut buffer).unwrap();
        buffer.extend_from_slice(b"\xa9\n");
        let line = extract_line(&mut buffer).unwrap();

        // ASSERT
        assert!(pending.is_none());
        assert_eq!(line.as_deref(), Some("muaké"));
    }

    #[test]
    fn extract_line_rejects_invalid_utf8_as_invalid_data() {
        // ARRANGE
        let mut buffer = b"\xff\n".to_vec();

        // ACT
        let error = extract_line(&mut buffer).unwrap_err();

        // ASSERT
        assert_eq!(error.kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn extract_rest_returns_unterminated_leftover_at_eof() {
        // ARRANGE
        let mut buffer = b"tail".to_vec();

        // ACT
        let rest = extract_rest(&mut buffer).unwrap();
        let empty = extract_rest(&mut buffer).unwrap();

        // ASSERT
        assert_eq!(rest.as_deref(), Some("tail"));
        assert!(empty.is_none());
        assert_eq!(buffer, Vec::<u8>::new());
    }
}
