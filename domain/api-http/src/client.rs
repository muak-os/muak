//! HTTP/2 client connections and request builders.

use core::time::Duration;

use api::error::ApiError;
use hyper::body::Bytes;
use hyper::client::conn::http2;
use hyper::{Request, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncWrite};

/// Cloneable HTTP/2 client with no default request timeout.
#[derive(Clone)]
pub struct Client {
    sender: http2::SendRequest<crate::Body>,
}

impl Client {
    /// Returns whether the underlying HTTP/2 connection can accept a request.
    #[must_use = "callers must check readiness before reusing a connection"]
    pub fn is_ready(&self) -> bool {
        self.sender.is_ready()
    }

    /// Sends a request without any timeout.
    ///
    /// # Errors
    ///
    /// Returns `Unavailable` when the connection is closed or the request
    /// cannot be sent.
    pub async fn send(
        &mut self,
        req: Request<crate::Body>,
    ) -> Result<Response<hyper::body::Incoming>, ApiError> {
        self.sender
            .send_request(req)
            .await
            .map_err(|error| ApiError::unavailable(format!("request failed: {error}")))
    }

    /// Sends a JSON request and decodes the response within one timeout.
    ///
    /// # Errors
    ///
    /// Returns `Timeout` when the deadline elapses across headers or body,
    /// `Unavailable` for transport failures, and the decoded HTTP error for
    /// non-success responses.
    pub async fn call<T: DeserializeOwned>(
        &mut self,
        req: Request<crate::Body>,
        timeout: Duration,
    ) -> Result<T, ApiError> {
        let exchange = async {
            let response = self.send(req).await?;

            crate::json::expect(response).await
        };

        match tokio::time::timeout(timeout, exchange).await {
            Ok(result) => result,
            Err(_) => Err(ApiError::timeout("request timed out")),
        }
    }

    /// Sends an empty-body request and accepts an empty response within one
    /// timeout.
    ///
    /// # Errors
    ///
    /// Returns `Timeout` when the deadline elapses, `Unavailable` for
    /// transport failures, and the decoded HTTP error for non-success
    /// responses.
    pub async fn call_empty(
        &mut self,
        req: Request<crate::Body>,
        timeout: Duration,
    ) -> Result<(), ApiError> {
        let exchange = async {
            let response = self.send(req).await?;

            crate::json::expect_empty(response).await
        };

        match tokio::time::timeout(timeout, exchange).await {
            Ok(result) => result,
            Err(_) => Err(ApiError::timeout("request timed out")),
        }
    }
}

/// Performs an HTTP/2 client handshake with a handshake-only timeout.
///
/// # Errors
///
/// Returns `Unavailable` when the handshake fails and `Timeout` when the
/// handshake deadline elapses.
pub async fn handshake<T>(io: T, timeout: Duration) -> Result<Client, ApiError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    match tokio::time::timeout(timeout, perform_handshake(io)).await {
        Ok(result) => result,
        Err(_) => Err(ApiError::timeout("HTTP/2 handshake timed out")),
    }
}

/// Connects to a Unix socket and performs an HTTP/2 handshake with a total
/// timeout.
///
/// # Errors
///
/// Returns `Unavailable` when the connection or handshake fails and `Timeout`
/// when the deadline elapses.
pub async fn connect_unix(path: &std::path::Path, timeout: Duration) -> Result<Client, ApiError> {
    let connect = async {
        let stream = tokio::net::UnixStream::connect(path)
            .await
            .map_err(|error| {
                ApiError::unavailable(format!("failed to connect to {}: {error}", path.display()))
            })?;

        perform_handshake(stream).await
    };

    match tokio::time::timeout(timeout, connect).await {
        Ok(result) => result,
        Err(_) => Err(ApiError::timeout("connection timed out")),
    }
}

/// Builds a JSON request with a JSON content type.
///
/// # Errors
///
/// Returns an internal error when the body cannot be serialized or an invalid
/// request error when the request cannot be built.
pub fn json_request<T: Serialize>(
    method: api::route::Method,
    path: &str,
    body: &T,
) -> Result<Request<crate::Body>, ApiError> {
    let bytes = serde_json::to_vec(body).map_err(|error| {
        ApiError::internal(format!("failed to serialize request body: {error}"))
    })?;

    build(
        method,
        path,
        Some("application/json"),
        crate::Body::Full(Bytes::from(bytes)),
    )
}

/// Builds a request with an empty body and no content type.
///
/// # Errors
///
/// Returns an invalid request error when the request cannot be built.
pub fn empty_request(
    method: api::route::Method,
    path: &str,
) -> Result<Request<crate::Body>, ApiError> {
    build(method, path, None, crate::Body::Empty)
}

/// Builds a request with the given content type and body.
///
/// # Errors
///
/// Returns an invalid request error when the request cannot be built.
pub fn raw_request(
    method: api::route::Method,
    path: &str,
    content_type: &'static str,
    body: crate::Body,
) -> Result<Request<crate::Body>, ApiError> {
    build(method, path, Some(content_type), body)
}

async fn perform_handshake<T>(io: T) -> Result<Client, ApiError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (sender, connection) = http2::handshake(
        hyper_util::rt::TokioExecutor::new(),
        hyper_util::rt::TokioIo::new(io),
    )
    .await
    .map_err(|error| ApiError::unavailable(format!("HTTP/2 handshake failed: {error}")))?;

    tokio::spawn(async move {
        let _connection_result = connection.await;
    });

    Ok(Client { sender })
}

fn build(
    method: api::route::Method,
    path: &str,
    content_type: Option<&'static str>,
    body: crate::Body,
) -> Result<Request<crate::Body>, ApiError> {
    let mut builder = Request::builder().method(http_method(method)).uri(path);
    if let Some(content_type) = content_type {
        builder = builder.header(hyper::header::CONTENT_TYPE, content_type);
    }

    builder
        .body(body)
        .map_err(|error| ApiError::invalid_request(format!("failed to build request: {error}")))
}

const fn http_method(method: api::route::Method) -> hyper::Method {
    match method {
        api::route::Method::Get => hyper::Method::GET,
        api::route::Method::Post => hyper::Method::POST,
        api::route::Method::Put => hyper::Method::PUT,
        api::route::Method::Delete => hyper::Method::DELETE,
    }
}

#[cfg(test)]
mod tests {
    use api::error::Code;
    use http_body_util::BodyExt as _;
    use hyper::Method;

    use super::*;

    #[tokio::test]
    async fn json_request_sets_method_path_content_type_and_body() {
        // ARRANGE
        let payload = serde_json::json!({"value": 7_i32});

        // ACT
        let request = json_request(api::route::Method::Post, "/v1/test", &payload).unwrap();
        let method = request.method().clone();
        let path = request.uri().path().to_owned();
        let content_type = request
            .headers()
            .get(hyper::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = request.into_body().collect().await.unwrap().to_bytes();

        // ASSERT
        assert_eq!(method, Method::POST);
        assert_eq!(path, "/v1/test");
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(body.as_ref(), br#"{"value":7}"#);
    }

    #[test]
    fn empty_request_has_no_content_type_and_empty_body() {
        // ARRANGE
        let method = api::route::Method::Delete;

        // ACT
        let request = empty_request(method, "/v1/item").unwrap();

        // ASSERT
        assert_eq!(request.method(), Method::DELETE);
        assert_eq!(request.uri().path(), "/v1/item");
        assert!(request.headers().get(hyper::header::CONTENT_TYPE).is_none());
        assert!(matches!(request.body(), crate::Body::Empty));
    }

    #[tokio::test]
    async fn raw_request_accepts_given_content_type_and_body() {
        // ARRANGE
        let body = crate::Body::Full(Bytes::from_static(b"raw"));

        // ACT
        let request = raw_request(
            api::route::Method::Put,
            "/v1/upload",
            "application/octet-stream",
            body,
        )
        .unwrap();
        let method = request.method().clone();
        let content_type = request
            .headers()
            .get(hyper::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let bytes = request.into_body().collect().await.unwrap().to_bytes();

        // ASSERT
        assert_eq!(method, Method::PUT);
        assert_eq!(content_type.as_deref(), Some("application/octet-stream"));
        assert_eq!(bytes.as_ref(), b"raw");
    }

    #[test]
    fn invalid_path_returns_invalid_request() {
        // ARRANGE
        let payload = serde_json::json!({});

        // ACT
        let result = json_request(api::route::Method::Get, "/bad path", &payload);
        let Err(error) = result else {
            panic!("invalid path should fail");
        };

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
    }
}
