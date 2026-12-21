//! Shared fixtures for reconcile-api-unix transport integration tests.

#![cfg(test)]

use alloc::sync::Arc;
use core::fmt::Write as _;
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
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_stream::wrappers::ReceiverStream;

pub(super) const LINK_API: &str = "network.reconcile.dev/v1alpha1";
pub(super) const LINK_KIND: &str = "Link";
pub(super) const PLAIN_API: &str = "example.reconcile.dev/v1";
pub(super) const PLAIN_KIND: &str = "Plain";

pub(super) const TEST_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) struct Document {
    api_version: &'static str,
    table: &'static str,
    name: String,
    spec: Value,
}

pub(super) struct TestServer {
    path: PathBuf,
    _dir: TempDir,
    task: JoinHandle<()>,
}

pub(super) struct RawResponse {
    pub(super) status: u16,
    pub(super) content_type: Option<String>,
    pub(super) body: Vec<u8>,
}

type RawBody = StreamBody<ReceiverStream<Result<Frame<Bytes>, std::io::Error>>>;

impl TestServer {
    pub(super) fn start(api: Api) -> Self {
        Self::start_shared(Arc::new(api))
    }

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

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn alive(&self) -> bool {
        !self.task.is_finished()
    }

    pub(super) async fn shutdown(mut self) {
        self.task.abort();
        let _result = (&mut self.task).await;
    }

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
    pub(super) fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

pub(super) async fn timed<F: Future>(future: F) -> F::Output {
    tokio::time::timeout(TEST_TIMEOUT, future).await.unwrap()
}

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
    let definitions = vec![
        Definition::parse(&link).unwrap(),
        Definition::parse(&plain).unwrap(),
    ];

    Registry::from_definitions(definitions).unwrap()
}

pub(super) fn store() -> Store {
    Store::new(registry())
}

pub(super) const fn fixed_clock() -> Timestamp {
    Timestamp::new(5)
}

pub(super) fn api() -> Api {
    api_with(WatchPolicy::default(), Limits::default())
}

pub(super) fn api_with(policy: WatchPolicy, limits: Limits) -> Api {
    Api::new(store(), Arc::new(NoPersistence))
        .with_clock(fixed_clock)
        .with_watch_policy(policy)
        .with_limits(limits)
}

pub(super) fn link_document(name: &str, extra: Value) -> Document {
    let mut spec = json!({"type": "dummy"});
    if let (Some(target), Value::Object(extra_object)) = (spec.as_object_mut(), extra) {
        for (key, value) in extra_object {
            target.insert(key, value);
        }
    }

    Document {
        api_version: LINK_API,
        table: "link",
        name: String::from(name),
        spec,
    }
}

pub(super) fn plain_document(name: &str) -> Document {
    Document {
        api_version: PLAIN_API,
        table: "plain",
        name: String::from(name),
        spec: json!({}),
    }
}

pub(super) fn link_header() -> String {
    let mut header = String::from("api_version = ");
    header.push_str(&toml_string(LINK_API));
    header.push('\n');

    header
}

pub(super) fn apply_body(documents: &[Document]) -> Vec<u8> {
    assert!(
        !documents.is_empty(),
        "apply body requires at least one document"
    );
    let first = documents.first().unwrap();
    assert!(
        documents
            .iter()
            .all(|document| document.api_version == first.api_version),
        "one TOML resource file carries a single api_version"
    );

    let mut body = String::from("api_version = ");
    body.push_str(&toml_string(first.api_version));
    body.push('\n');
    for document in documents {
        body.push_str("\n[[");
        body.push_str(document.table);
        body.push_str("]]\nname = ");
        body.push_str(&toml_string(&document.name));
        body.push('\n');
        for (key, value) in document.spec.as_object().into_iter().flatten() {
            body.push_str(key);
            body.push_str(" = ");
            body.push_str(&toml_scalar(value));
            body.push('\n');
        }
    }

    body.into_bytes()
}

pub(super) async fn apply(client: &mut Client, documents: &[Document]) -> Response {
    let body = apply_body(documents);

    client
        .request_with_content_type("POST", "/apply", Some("application/toml"), Some(&body))
        .await
        .unwrap()
}

pub(super) async fn get(client: &mut Client, path: &str) -> Response {
    client.request("GET", path, None).await.unwrap()
}

pub(super) async fn put(client: &mut Client, path: &str, body: &[u8]) -> Response {
    client.request("PUT", path, Some(body)).await.unwrap()
}

pub(super) async fn delete(client: &mut Client, path: &str) -> Response {
    client.request("DELETE", path, None).await.unwrap()
}

pub(super) fn status_body(observed_generation: u64, status: &Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "observed_generation": observed_generation,
        "status": status
    }))
    .unwrap()
}

pub(super) fn finalizers_body(finalizers: &[&str]) -> Vec<u8> {
    serde_json::to_vec(&json!({"finalizers": finalizers})).unwrap()
}

pub(super) fn envelope(response: &Response) -> Value {
    response.json().unwrap()
}

fn toml_string(value: &str) -> String {
    let mut quoted = String::from("\"");
    for character in value.chars() {
        match character {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\u{08}' => quoted.push_str("\\b"),
            '\t' => quoted.push_str("\\t"),
            '\n' => quoted.push_str("\\n"),
            '\u{0C}' => quoted.push_str("\\f"),
            '\r' => quoted.push_str("\\r"),
            control if control.is_control() => {
                write!(quoted, "\\u{:04X}", u32::from(control)).unwrap();
            }
            other => quoted.push(other),
        }
    }
    quoted.push('"');

    quoted
}

fn toml_scalar(value: &Value) -> String {
    match *value {
        Value::String(ref text) => toml_string(text),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(ref number) => number.to_string(),
        ref other @ (Value::Null | Value::Array(_) | Value::Object(_)) => {
            panic!("unsupported TOML fixture value {other}")
        }
    }
}
