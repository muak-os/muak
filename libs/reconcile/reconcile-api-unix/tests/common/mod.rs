//! Shared fixtures for reconcile-api-unix transport integration tests.

#![cfg(test)]

use alloc::sync::Arc;
use core::future::Future;
use core::time::Duration;
use std::path::{Path, PathBuf};

use http_body_util::{BodyExt as _, StreamBody};
use hyper::body::{Bytes, Frame};
use hyper::client::conn::http2;
use hyper::header::{CONTENT_TYPE, HeaderName, HeaderValue};
use hyper::{Method, Request};
use hyper_util::rt::{TokioExecutor, TokioIo};
use reconcile_api::api::Api;
use reconcile_api::types::{Limits, NoPersistence, WatchPolicy};
use reconcile_api_unix::client::{Client, Response};
use reconcile_api_unix::server::Server;
use reconcile_core::definition::Definition;
use reconcile_core::meta::Timestamp;
use reconcile_core::registry::Registry;
use reconcile_store::store::Store;
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_stream::wrappers::ReceiverStream;

/// API version shared by the Link test kind.
pub(super) const LINK_API: &str = "network.muak.dev/v1alpha1";
/// Kind name of the status-enabled test resource.
pub(super) const LINK_KIND: &str = "Link";
/// API version of the status-less Plain test kind.
pub(super) const PLAIN_API: &str = "example.muak.dev/v1";
/// Kind name of the status-less test resource.
pub(super) const PLAIN_KIND: &str = "Plain";

/// Maximum duration allowed for each async test body.
pub(super) const TEST_TIMEOUT: Duration = Duration::from_secs(5);

/// Test server fixture owning a temp socket directory and accept task.
pub(super) struct TestServer {
    path: PathBuf,
    _dir: TempDir,
    task: JoinHandle<()>,
}

/// Raw client response with buffered bytes.
pub(super) struct RawResponse {
    /// HTTP status code.
    pub(super) status: u16,
    /// Response content type when present.
    pub(super) content_type: Option<String>,
    /// Collected response bytes.
    pub(super) body: Vec<u8>,
}

type RawBody = StreamBody<ReceiverStream<Result<Frame<Bytes>, std::io::Error>>>;

impl TestServer {
    /// Starts a server over the default test API.
    pub(super) fn start(api: Api) -> Self {
        Self::start_shared(Arc::new(api))
    }

    /// Starts a server over an already shared test API.
    pub(super) fn start_shared(api: Arc<Api>) -> Self {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("reconcile.sock");
        let server = Server::bind(&path, api).unwrap();
        let task = tokio::spawn(async move {
            let _result = server.serve().await;
        });

        Self {
            path,
            _dir: dir,
            task,
        }
    }

    /// Returns the socket path of the running server.
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Returns whether the accept loop task is still running.
    pub(super) fn alive(&self) -> bool {
        !self.task.is_finished()
    }

    /// Aborts the accept task and waits for the server future to drop.
    pub(super) async fn shutdown(mut self) {
        self.task.abort();
        let _result = (&mut self.task).await;
    }

    /// Connects a fresh client to the test server.
    pub(super) async fn client(&self) -> Client {
        Client::connect(self.path()).await.unwrap()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl RawResponse {
    /// Parses the response bytes as JSON.
    pub(super) fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

/// Runs a test future under the shared timeout.
pub(super) async fn timed<F: Future>(future: F) -> F::Output {
    tokio::time::timeout(TEST_TIMEOUT, future).await.unwrap()
}

/// Sends a raw HTTP/2 request without a content length header.
pub(super) async fn raw_request(
    socket: &Path,
    method: &str,
    uri: &str,
    headers: Vec<(&str, HeaderValue)>,
    chunks: Vec<Vec<u8>>,
) -> RawResponse {
    let stream = UnixStream::connect(socket).await.unwrap();
    let io = TokioIo::new(stream);
    let (mut sender, connection) = http2::handshake::<_, _, RawBody>(TokioExecutor::new(), io)
        .await
        .unwrap();
    let task = tokio::spawn(async move {
        let _result = connection.await;
    });
    let (tx, rx) = mpsc::channel(chunks.len().max(1));
    for chunk in chunks {
        tx.send(Ok(Frame::data(Bytes::from(chunk)))).await.unwrap();
    }
    drop(tx);
    let mut request: Request<RawBody> = Request::new(StreamBody::new(ReceiverStream::new(rx)));
    *request.method_mut() = Method::from_bytes(method.as_bytes()).unwrap();
    *request.uri_mut() = format!("http://localhost{uri}").parse().unwrap();
    for (name, value) in headers {
        request
            .headers_mut()
            .insert(HeaderName::from_bytes(name.as_bytes()).unwrap(), value);
    }
    sender.ready().await.unwrap();
    let response = sender.send_request(request).await.unwrap();
    let status = response.status().as_u16();
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body = response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    task.abort();

    RawResponse {
        status,
        content_type,
        body,
    }
}

/// Builds an empty test registry with Link and Plain definitions.
pub(super) fn registry() -> Registry {
    let link = json!({
        "api_version": LINK_API,
        "kind": LINK_KIND,
        "plural": "links",
        "singular": "link",
        "short_names": ["ln"],
        "status": true,
        "conditions": true,
        "cardinality": "many",
        "name_schema": {
            "type": "string",
            "minLength": 1_u64,
            "maxLength": 15_u64,
            "forbiddenCharacters": "/:",
            "forbidWhitespace": true,
            "not": {"enum": [".", ".."]}
        },
        "spec_schema": {
            "type": "object",
            "additionalProperties": false,
            "required": ["type"],
            "properties": {
                "type": {"type": "string", "enum": ["dummy"]},
                "up": {"type": "boolean", "default": false},
                "mtu": {"type": "integer", "minimum": 576_i64, "maximum": 0xFFFF_i64}
            }
        },
        "status_schema": {
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "ready": {"type": "boolean"},
                "exists": {"type": "boolean"},
                "admin": {"type": "boolean"},
                "mtu": {"type": "integer"}
            }
        },
        "print_columns": [
            {"name": "Ready", "path": "status.ready"},
            {"name": "Admin", "path": "status.admin"},
            {"name": "Mtu", "path": "status.mtu"},
            {"name": "Type", "path": "spec.type"}
        ]
    });
    let plain = json!({
        "api_version": PLAIN_API,
        "kind": PLAIN_KIND,
        "plural": "plains",
        "singular": "plain",
        "short_names": ["pl"],
        "spec_schema": {
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "value": {"type": "string", "default": "unset"}
            }
        },
        "print_columns": [{"name": "Value", "path": "spec.value"}]
    });
    let document = json!({
        "api_version": "muak.dev/v1",
        "definition": [link, plain]
    });
    let definitions = Definition::parse_document(&document).unwrap();

    Registry::from_definitions(definitions).unwrap()
}

/// Builds an empty store backed by the shared test registry.
pub(super) fn store() -> Store {
    Store::new(registry())
}

/// Fixed clock stamping every test write with 5.
pub(super) const fn fixed_clock() -> Timestamp {
    Timestamp::new(5)
}

/// Builds a service with default watch policy and limits.
pub(super) fn api() -> Api {
    api_with(WatchPolicy::default(), Limits::default())
}

/// Builds a service with custom watch policy and limits.
pub(super) fn api_with(policy: WatchPolicy, limits: Limits) -> Api {
    Api::new(store(), Arc::new(NoPersistence))
        .with_clock(fixed_clock)
        .with_watch_policy(policy)
        .with_limits(limits)
}

/// Builds one JSON apply document object.
pub(super) fn document(api_version: &str, kind: &str, name: &str, spec: Value) -> Value {
    let mut object = Map::new();
    object.insert(
        String::from("api_version"),
        Value::String(String::from(api_version)),
    );
    object.insert(String::from("kind"), Value::String(String::from(kind)));
    object.insert(String::from("name"), Value::String(String::from(name)));
    object.insert(String::from("spec"), spec);

    Value::Object(object)
}

/// Builds a Link document with the required dummy type field.
pub(super) fn link_document(name: &str, extra: Value) -> Value {
    let mut spec = json!({"type": "dummy"});
    if let (Some(target), Value::Object(extra_object)) = (spec.as_object_mut(), extra) {
        for (key, value) in extra_object {
            target.insert(key, value);
        }
    }

    document(LINK_API, LINK_KIND, name, spec)
}

/// Builds a Plain document with an empty spec.
pub(super) fn plain_document(name: &str) -> Value {
    document(PLAIN_API, PLAIN_KIND, name, json!({}))
}

/// Serializes JSON apply documents.
pub(super) fn apply_body(documents: &[Value]) -> Vec<u8> {
    serde_json::to_vec(documents).unwrap()
}

/// Applies JSON documents through the client and returns the response.
pub(super) async fn apply(client: &mut Client, documents: &[Value]) -> Response {
    let body = apply_body(documents);

    client.request("POST", "/apply", Some(&body)).await.unwrap()
}

/// Sends a GET request through the client and returns the response.
pub(super) async fn get(client: &mut Client, path: &str) -> Response {
    client.request("GET", path, None).await.unwrap()
}

/// Sends a PUT request with a JSON body through the client.
pub(super) async fn put(client: &mut Client, path: &str, body: &[u8]) -> Response {
    client.request("PUT", path, Some(body)).await.unwrap()
}

/// Sends a DELETE request through the client and returns the response.
pub(super) async fn delete(client: &mut Client, path: &str) -> Response {
    client.request("DELETE", path, None).await.unwrap()
}

/// Builds a status update body.
pub(super) fn status_body(observed_generation: u64, status: &Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "observed_generation": observed_generation,
        "status": status
    }))
    .unwrap()
}

/// Builds a finalizer update body.
pub(super) fn finalizers_body(finalizers: &[&str]) -> Vec<u8> {
    serde_json::to_vec(&json!({"finalizers": finalizers})).unwrap()
}

/// Parses one JSON error envelope from a response.
pub(super) fn envelope(response: &Response) -> Value {
    response.json().unwrap()
}
