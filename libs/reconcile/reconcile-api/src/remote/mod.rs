//! HTTP/2 client for an API served over a Unix socket.

mod events;
mod request;

use core::fmt;
use std::path::Path;

use events::forward;
use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http2::{self, SendRequest};
use hyper::{Method, Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use request::{build, path, request_json};
use serde::de::DeserializeOwned;
use tokio::net::UnixStream;
use tokio::sync::mpsc;

use crate::wire::{
    ApiErrorJson, ApplyResultJson, DocumentJson, FinalizerJson, JournalRecordJson, ResourceJson,
    StatusUpdateJson, VersionJson, WatchEventJson,
};

const CHANNEL_CAPACITY: usize = 16;

/// Failure returned by [`Client`] calls.
#[derive(Debug)]
pub enum ClientError {
    /// The API rejected the request.
    Api(ApiErrorJson),
    /// The connection failed.
    Http(hyper::Error),
    /// The socket could not be used.
    Io(std::io::Error),
    /// A body could not be encoded or decoded.
    Json(serde_json::Error),
    /// The response carried an unexpected status without an error body.
    Status(u16),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Api(ref error) => write!(f, "{}: {}", error.code, error.message),
            Self::Http(ref error) => write!(f, "connection failure: {error}"),
            Self::Io(ref error) => write!(f, "socket failure: {error}"),
            Self::Json(ref error) => write!(f, "body failure: {error}"),
            Self::Status(code) => write!(f, "unexpected status {code}"),
        }
    }
}

impl core::error::Error for ClientError {}

/// Client for an API served over a Unix socket.
pub struct Client {
    sender: SendRequest<Full<Bytes>>,
}

/// Stream of watch events returned by [`Client::watch`].
pub struct WatchEvents {
    receiver: mpsc::Receiver<Result<WatchEventJson, ClientError>>,
}

impl WatchEvents {
    /// Returns the next event, or [`None`] once the stream is closed.
    pub async fn next(&mut self) -> Option<Result<WatchEventJson, ClientError>> {
        self.receiver.recv().await
    }
}

impl Client {
    /// Adds a finalizer to a resource.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Api`] when the API rejects the write and
    /// [`ClientError::Io`] when a path segment cannot form a request URI.
    pub async fn add_finalizer(
        &self,
        plural: &str,
        name: &str,
        finalizer: &FinalizerJson,
    ) -> Result<VersionJson, ClientError> {
        let path = path(&["v1", plural, name, "finalizers"]);

        self.call(request_json(Method::POST, &path, finalizer)?)
            .await
    }

    /// Applies documents of a resource kind.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Api`] when the API rejects a document and
    /// [`ClientError::Io`] when a path segment cannot form a request URI.
    pub async fn apply(
        &self,
        plural: &str,
        documents: &[DocumentJson],
    ) -> Result<ApplyResultJson, ClientError> {
        let path = path(&["v1", plural]);

        self.call(request_json(Method::POST, &path, &documents)?)
            .await
    }

    /// Connects to the socket and starts the HTTP/2 connection driver.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Io`] when the socket cannot be connected and
    /// [`ClientError::Http`] when the HTTP/2 handshake fails.
    pub async fn connect(socket_path: &Path) -> Result<Self, ClientError> {
        let stream = UnixStream::connect(socket_path)
            .await
            .map_err(ClientError::Io)?;
        let (sender, connection) = http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .map_err(ClientError::Http)?;

        tokio::spawn(async move {
            let _outcome = connection.await;
        });

        Ok(Self { sender })
    }

    /// Deletes a resource.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Api`] when the API rejects the delete and
    /// [`ClientError::Io`] when a path segment cannot form a request URI.
    pub async fn delete(&self, plural: &str, name: &str) -> Result<(), ClientError> {
        let path = path(&["v1", plural, name]);

        self.call_empty(build(Method::DELETE, &path, Vec::new())?)
            .await
    }

    /// Returns one resource.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Api`] when the resource is missing and
    /// [`ClientError::Io`] when a path segment cannot form a request URI.
    pub async fn get(&self, plural: &str, name: &str) -> Result<ResourceJson, ClientError> {
        let path = path(&["v1", plural, name]);

        self.call(build(Method::GET, &path, Vec::new())?).await
    }

    /// Returns the journal records of a resource in insertion order, oldest
    /// first.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Api`] when the kind is unknown and
    /// [`ClientError::Io`] when a path segment cannot form a request URI.
    pub async fn journal(
        &self,
        plural: &str,
        name: &str,
    ) -> Result<Vec<JournalRecordJson>, ClientError> {
        let path = path(&["v1", "journal", plural, name]);

        self.call(build(Method::GET, &path, Vec::new())?).await
    }

    /// Returns the resources of a kind.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Api`] when the API rejects the read and
    /// [`ClientError::Io`] when a path segment cannot form a request URI.
    pub async fn list(&self, plural: &str) -> Result<Vec<ResourceJson>, ClientError> {
        let path = path(&["v1", plural]);

        self.call(build(Method::GET, &path, Vec::new())?).await
    }

    /// Records a journal entry.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Api`] when the API rejects the entry and
    /// [`ClientError::Io`] when a path segment cannot form a request URI.
    pub async fn record_journal(&self, entry: &JournalRecordJson) -> Result<(), ClientError> {
        let path = path(&["v1", "journal"]);

        self.call_empty(request_json(Method::POST, &path, entry)?)
            .await
    }

    /// Removes a finalizer from a resource.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Api`] when the API rejects the write and
    /// [`ClientError::Io`] when a path segment cannot form a request URI.
    pub async fn remove_finalizer(
        &self,
        plural: &str,
        name: &str,
        finalizer: &str,
    ) -> Result<VersionJson, ClientError> {
        let path = path(&["v1", plural, name, "finalizers", finalizer]);

        self.call(build(Method::DELETE, &path, Vec::new())?).await
    }

    /// Writes the status of a resource.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Api`] when the API rejects the write and
    /// [`ClientError::Io`] when a path segment cannot form a request URI.
    pub async fn update_status(
        &self,
        plural: &str,
        name: &str,
        update: &StatusUpdateJson,
    ) -> Result<VersionJson, ClientError> {
        let path = path(&["v1", plural, name, "status"]);

        self.call(request_json(Method::PUT, &path, update)?).await
    }

    /// Streams the events of a kind that happened after `from`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Api`] when the API rejects the watch and
    /// [`ClientError::Io`] when a path segment cannot form a request URI.
    pub async fn watch(&self, plural: &str, from: u64) -> Result<WatchEvents, ClientError> {
        let path = format!("{}?watch=1&from={from}", path(&["v1", plural]));
        let response = self
            .exchange(build(Method::GET, &path, Vec::new())?)
            .await?;
        let (sender, receiver) = mpsc::channel(CHANNEL_CAPACITY);

        tokio::spawn(async move {
            forward(response, sender).await;
        });

        Ok(WatchEvents { receiver })
    }

    async fn call<J: DeserializeOwned>(
        &self,
        request: Request<Full<Bytes>>,
    ) -> Result<J, ClientError> {
        let response = self.exchange(request).await?;
        let bytes = body(response).await?;

        serde_json::from_slice(&bytes).map_err(ClientError::Json)
    }

    async fn call_empty(&self, request: Request<Full<Bytes>>) -> Result<(), ClientError> {
        let _response = self.exchange(request).await?;

        Ok(())
    }

    async fn exchange(
        &self,
        request: Request<Full<Bytes>>,
    ) -> Result<Response<Incoming>, ClientError> {
        let mut sender = self.sender.clone();
        let response = sender
            .send_request(request)
            .await
            .map_err(ClientError::Http)?;
        let status = response.status();

        if status.is_success() {
            return Ok(response);
        }

        let bytes = body(response).await?;

        match serde_json::from_slice::<ApiErrorJson>(&bytes) {
            Ok(error) => Err(ClientError::Api(error)),
            Err(_error) => Err(ClientError::Status(status.as_u16())),
        }
    }
}

async fn body(response: Response<Incoming>) -> Result<Bytes, ClientError> {
    Ok(response
        .into_body()
        .collect()
        .await
        .map_err(ClientError::Http)?
        .to_bytes())
}
