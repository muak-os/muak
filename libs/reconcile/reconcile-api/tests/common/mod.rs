//! Shared fixtures for the reconcile-api integration tests.

#![cfg(test)]

extern crate alloc;

use alloc::sync::Arc;
use core::any::{Any, TypeId};
use core::time::Duration;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http2;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use reconcile_api::api::{Api, Limits, WatchPolicy};
use reconcile_api::codec::{KindJson, reject_unknown_json};
use reconcile_api::transport::Server;
use reconcile_core::definition::{
    ColumnValue, Definition, PrintColumn, ValidationContext, ValidationError, ValidationErrors,
};
use reconcile_core::impl_any_resource;
use reconcile_core::key::{ApiVersion, Key, Kind, Name};
use reconcile_core::meta::{Meta, ResourceVersion, Timestamp};
use reconcile_core::registry::Registry;
use reconcile_core::resource::Resource;
use reconcile_core::text::{FieldPath, Reason, Text};
use reconcile_store::document::Document;
use reconcile_store::errors::StoreError;
use reconcile_store::events::WatchStream;
use reconcile_store::in_memory::MemoryStore;
use reconcile_store::shared::StoreHandle;
use reconcile_store::store::{
    ApplyResult, FinalizerOutcome, ListResult, Precondition, Selector, Store,
};
use reconcile_store::updates::StatusUpdate;
use reconcile_store::views::ResourceView;
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use tokio::net::UnixStream;
use tokio::task::JoinHandle;

/// API version every test kind is registered under.
pub const API_VERSION: ApiVersion = ApiVersion::new("muak.dev/v1");

/// API version string the tests send on the wire.
pub const API_VERSION_STR: &str = "muak.dev/v1";

/// Kind of the primary test resource.
pub const TEST_KIND: Kind = Kind::new("Test");

/// Kind of the no-status test resource.
pub const NO_STATUS_KIND: Kind = Kind::new("NoStatus");

/// Kind of the multi-failure test resource.
pub const PAIR_KIND: Kind = Kind::new("Pair");

const READY_COLUMN: PrintColumn = PrintColumn::new("READY", ready_column);
const VALUE_COLUMN: PrintColumn = PrintColumn::new("VALUE", value_column);
const LABEL_COLUMN: PrintColumn = PrintColumn::new("LABEL", label_column);

static TEST_COLUMNS: [PrintColumn; 3] = [READY_COLUMN, VALUE_COLUMN, LABEL_COLUMN];

/// Static definition of the primary test kind.
pub const TEST_DEFINITION: Definition =
    Definition::for_resource::<TestResource>(API_VERSION, TEST_KIND, "tests", "test", validate)
        .with_short_names(&["ts"])
        .with_columns(&TEST_COLUMNS)
        .with_status();

/// Static definition of the no-status test kind.
pub const NO_STATUS_DEFINITION: Definition = Definition::for_resource::<NoStatusResource>(
    API_VERSION,
    NO_STATUS_KIND,
    "nostatuses",
    "nostatus",
    accept,
);

/// Static definition of the multi-failure test kind.
pub const PAIR_DEFINITION: Definition = Definition::for_resource::<PairResource>(
    API_VERSION,
    PAIR_KIND,
    "pairs",
    "pair",
    validate_pair,
)
.with_short_names(&["pr"]);

/// Definitions backing the test registry.
pub static DEFINITIONS: [Definition; 3] = [TEST_DEFINITION, NO_STATUS_DEFINITION, PAIR_DEFINITION];

static TEST_CODEC: TestCodec = TestCodec;
static NO_STATUS_CODEC: NoStatusCodec = NoStatusCodec;
static PAIR_CODEC: PairCodec = PairCodec;

/// Codecs backing the test service.
pub static CODECS: [&dyn KindJson; 3] = [&TEST_CODEC, &NO_STATUS_CODEC, &PAIR_CODEC];

/// Spec of the primary test resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TestSpec {
    /// Arbitrary value rejected when zero.
    pub value: u32,
}

/// Status of the primary test resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TestStatus {
    /// Whether the resource is ready.
    pub ready: bool,
}

/// Concrete primary test resource kind.
#[derive(Clone)]
pub struct TestResource {
    /// Resource metadata.
    pub meta: Meta,
    /// Desired state.
    pub spec: TestSpec,
    /// Observed state.
    pub status: TestStatus,
}

impl Resource for TestResource {
    const KIND: Kind = TEST_KIND;

    type Spec = TestSpec;
    type Status = TestStatus;

    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn meta_mut(&mut self) -> &mut Meta {
        &mut self.meta
    }

    fn new(meta: Meta, spec: Self::Spec, status: Self::Status) -> Self {
        Self { meta, spec, status }
    }

    fn spec(&self) -> &Self::Spec {
        &self.spec
    }

    fn spec_mut(&mut self) -> &mut Self::Spec {
        &mut self.spec
    }

    fn status(&self) -> &Self::Status {
        &self.status
    }

    fn status_mut(&mut self) -> &mut Self::Status {
        &mut self.status
    }
}

impl_any_resource!(TestResource);

/// Spec of the no-status test resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoStatusSpec {
    /// Arbitrary value.
    pub value: u32,
}

/// Concrete no-status test resource kind.
#[derive(Clone)]
pub struct NoStatusResource {
    /// Resource metadata.
    pub meta: Meta,
    /// Desired state.
    pub spec: NoStatusSpec,
    /// Empty status of a kind without a status subresource.
    pub status: (),
}

impl Resource for NoStatusResource {
    const KIND: Kind = NO_STATUS_KIND;

    type Spec = NoStatusSpec;
    type Status = ();

    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn meta_mut(&mut self) -> &mut Meta {
        &mut self.meta
    }

    fn new(meta: Meta, spec: Self::Spec, status: Self::Status) -> Self {
        Self { meta, spec, status }
    }

    fn spec(&self) -> &Self::Spec {
        &self.spec
    }

    fn spec_mut(&mut self) -> &mut Self::Spec {
        &mut self.spec
    }

    fn status(&self) -> &Self::Status {
        &self.status
    }

    fn status_mut(&mut self) -> &mut Self::Status {
        &mut self.status
    }
}

impl_any_resource!(NoStatusResource);

/// Spec of the multi-failure test resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PairSpec {
    /// Arbitrary value rejected with two failures when zero.
    pub value: u32,
}

/// Concrete multi-failure test resource kind.
#[derive(Clone)]
pub struct PairResource {
    /// Resource metadata.
    pub meta: Meta,
    /// Desired state.
    pub spec: PairSpec,
    /// Empty status of a kind without a status subresource.
    pub status: (),
}

impl Resource for PairResource {
    const KIND: Kind = PAIR_KIND;

    type Spec = PairSpec;
    type Status = ();

    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn meta_mut(&mut self) -> &mut Meta {
        &mut self.meta
    }

    fn new(meta: Meta, spec: Self::Spec, status: Self::Status) -> Self {
        Self { meta, spec, status }
    }

    fn spec(&self) -> &Self::Spec {
        &self.spec
    }

    fn spec_mut(&mut self) -> &mut Self::Spec {
        &mut self.spec
    }

    fn status(&self) -> &Self::Status {
        &self.status
    }

    fn status_mut(&mut self) -> &mut Self::Status {
        &mut self.status
    }
}

impl_any_resource!(PairResource);

struct TestCodec;

impl KindJson for TestCodec {
    fn decode_spec(&self, value: &Value) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
        Ok(Box::new(TestSpec {
            value: decode_u32(value)?,
        }))
    }

    fn decode_status(&self, value: &Value) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
        Ok(Box::new(TestStatus {
            ready: decode_ready(value)?,
        }))
    }

    fn encode_spec(&self, spec: &(dyn Any + Send + Sync)) -> Option<Value> {
        let spec = spec.downcast_ref::<TestSpec>()?;

        Some(json!({ "value": spec.value }))
    }

    fn encode_status(&self, status: &(dyn Any + Send + Sync)) -> Option<Value> {
        let status = status.downcast_ref::<TestStatus>()?;

        Some(json!({ "ready": status.ready }))
    }

    fn spec_type(&self) -> TypeId {
        TypeId::of::<TestSpec>()
    }

    fn status_type(&self) -> TypeId {
        TypeId::of::<TestStatus>()
    }
}

struct NoStatusCodec;

impl KindJson for NoStatusCodec {
    fn decode_spec(&self, value: &Value) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
        Ok(Box::new(NoStatusSpec {
            value: decode_u32(value)?,
        }))
    }

    fn decode_status(
        &self,
        _value: &Value,
    ) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
        Ok(Box::new(()))
    }

    fn encode_spec(&self, spec: &(dyn Any + Send + Sync)) -> Option<Value> {
        let spec = spec.downcast_ref::<NoStatusSpec>()?;

        Some(json!({ "value": spec.value }))
    }

    fn encode_status(&self, status: &(dyn Any + Send + Sync)) -> Option<Value> {
        encode_unit_status(status)
    }

    fn spec_type(&self) -> TypeId {
        TypeId::of::<NoStatusSpec>()
    }

    fn status_type(&self) -> TypeId {
        TypeId::of::<()>()
    }
}

struct PairCodec;

impl KindJson for PairCodec {
    fn decode_spec(&self, value: &Value) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
        Ok(Box::new(PairSpec {
            value: decode_u32(value)?,
        }))
    }

    fn decode_status(
        &self,
        _value: &Value,
    ) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
        Ok(Box::new(()))
    }

    fn encode_spec(&self, spec: &(dyn Any + Send + Sync)) -> Option<Value> {
        let spec = spec.downcast_ref::<PairSpec>()?;

        Some(json!({ "value": spec.value }))
    }

    fn encode_status(&self, status: &(dyn Any + Send + Sync)) -> Option<Value> {
        encode_unit_status(status)
    }

    fn spec_type(&self) -> TypeId {
        TypeId::of::<PairSpec>()
    }

    fn status_type(&self) -> TypeId {
        TypeId::of::<()>()
    }
}

/// Running HTTP/2 server bound to a temporary Unix socket.
pub struct TestServer {
    path: PathBuf,
    api: Arc<Api<MemoryStore>>,
    _dir: TempDir,
    handle: JoinHandle<std::io::Result<()>>,
}

impl TestServer {
    /// Starts a server with a freshly bound socket and spawned accept loop.
    ///
    /// # Panics
    ///
    /// Panics when the temporary directory or socket cannot be created.
    #[must_use = "the server must be used"]
    pub fn start(api: Api<MemoryStore>) -> Self {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("reconcile.sock");
        let api = Arc::new(api);
        let server = Server::bind(&path, Arc::clone(&api)).unwrap();
        let handle = tokio::spawn(server.serve());

        Self {
            path,
            api,
            _dir: dir,
            handle,
        }
    }

    /// Returns the socket path the server listens on.
    #[must_use = "the test needs the path"]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the service backing the server for direct fixture writes.
    #[must_use = "the service must be used"]
    pub fn api(&self) -> &Api<MemoryStore> {
        &self.api
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

/// Store test double recording unsubscribe calls before delegating to a memory store.
pub struct RecordingStore {
    inner: MemoryStore,
    unsubscribed: Arc<Mutex<Vec<u64>>>,
}

impl Store for RecordingStore {
    fn add_finalizer(
        &mut self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError> {
        self.inner.add_finalizer(key, finalizer, precondition, now)
    }

    fn apply(&mut self, documents: &[Document], now: Timestamp) -> Result<ApplyResult, StoreError> {
        self.inner.apply(documents, now)
    }

    fn delete(
        &mut self,
        key: &Key,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        self.inner.delete(key, precondition, now)
    }

    fn get(&self, key: &Key) -> Result<Option<ResourceView>, StoreError> {
        self.inner.get(key)
    }

    fn list(&self, kind: Kind, selector: &Selector) -> Result<ListResult, StoreError> {
        self.inner.list(kind, selector)
    }

    fn remove_finalizer(
        &mut self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<FinalizerOutcome, StoreError> {
        self.inner
            .remove_finalizer(key, finalizer, precondition, now)
    }

    fn unsubscribe(&self, id: u64) {
        self.unsubscribed.lock().unwrap().push(id);
        self.inner.unsubscribe(id);
    }

    fn update_status(
        &mut self,
        key: &Key,
        status: StatusUpdate,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError> {
        self.inner.update_status(key, status, precondition, now)
    }

    fn watch(&self, kind: Kind, from: ResourceVersion) -> WatchStream {
        self.inner.watch(kind, from)
    }
}

/// HTTP/2 prior-knowledge client over the test socket.
pub struct Client {
    sender: http2::SendRequest<Full<Bytes>>,
    _conn: JoinHandle<()>,
}

impl Client {
    /// Connects to the server socket and completes the HTTP/2 handshake.
    ///
    /// # Panics
    ///
    /// Panics when the socket connection or HTTP/2 handshake fails.
    pub async fn connect(server: &TestServer) -> Self {
        let stream = UnixStream::connect(server.path()).await.unwrap();
        let (sender, conn) = http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .unwrap();
        let handle = tokio::spawn(async move {
            let _result = conn.await;
        });

        Self {
            sender,
            _conn: handle,
        }
    }

    /// Sends one request and returns the response headers and streaming body.
    ///
    /// # Panics
    ///
    /// Panics when the request cannot be built or sent.
    pub async fn request(
        &mut self,
        method: &str,
        path: &str,
        body: Option<Vec<u8>>,
    ) -> Response<Incoming> {
        let mut builder = Request::builder()
            .method(method)
            .uri(format!("http://localhost{path}"));
        let payload = body.unwrap_or_default();
        if !payload.is_empty() {
            builder = builder.header(hyper::header::CONTENT_TYPE, "application/json");
        }
        let request = builder.body(Full::new(Bytes::from(payload))).unwrap();

        tokio::time::timeout(Duration::from_secs(5), self.sender.send_request(request))
            .await
            .expect("request timed out")
            .expect("request failed")
    }

    /// Sends one request with an explicit `content-length` header.
    ///
    /// # Panics
    ///
    /// Panics when the request cannot be built or sent.
    pub async fn request_declared(
        &mut self,
        method: &str,
        path: &str,
        body: Vec<u8>,
        length: u64,
    ) -> Response<Incoming> {
        let request = Request::builder()
            .method(method)
            .uri(format!("http://localhost{path}"))
            .header(hyper::header::CONTENT_TYPE, "application/json")
            .header(hyper::header::CONTENT_LENGTH, length.to_string())
            .body(Full::new(Bytes::from(body)))
            .unwrap();

        tokio::time::timeout(Duration::from_secs(5), self.sender.send_request(request))
            .await
            .expect("request timed out")
            .expect("request failed")
    }
}

/// Collected HTTP response with status, content type and body bytes.
pub struct HttpResponse {
    pub status: StatusCode,
    pub content_type: Option<String>,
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

/// Incremental NDJSON line reader over a streaming response body.
pub struct LineStream {
    body: Incoming,
    buffer: Vec<u8>,
    eof: bool,
}

enum Piece {
    Line(String),
    Eof(Option<String>),
    More,
}

impl LineStream {
    /// Wraps a response body.
    #[must_use = "the stream must be read"]
    pub fn new(body: Incoming) -> Self {
        Self {
            body,
            buffer: Vec::new(),
            eof: false,
        }
    }

    /// Reads the next line or `None` at EOF.
    ///
    /// # Panics
    ///
    /// Panics when `timeout` elapses before the next line or EOF.
    pub async fn next_line(&mut self, timeout: Duration) -> Option<String> {
        tokio::time::timeout(timeout, self.read_line())
            .await
            .unwrap()
    }

    async fn read_line(&mut self) -> Option<String> {
        let mut piece = next_piece(self).await;
        while matches!(piece, Piece::More) {
            piece = next_piece(self).await;
        }

        match piece {
            Piece::Line(line) => Some(line),
            Piece::Eof(rest) => rest,
            Piece::More => None,
        }
    }
}

/// Builds a registry over the test definitions.
#[must_use = "the registry must be used"]
pub fn registry() -> Registry {
    Registry::new(&DEFINITIONS)
}

/// Builds an empty shared memory store over the test registry.
#[must_use = "the store must be used"]
pub fn store() -> StoreHandle<MemoryStore> {
    StoreHandle::new(MemoryStore::new(registry()))
}

/// Builds an empty shared recording store and returns the handle and recorded unsubscribe ids.
#[must_use = "the store and log must be used"]
pub fn recording_store() -> (StoreHandle<RecordingStore>, Arc<Mutex<Vec<u64>>>) {
    let unsubscribed = Arc::new(Mutex::new(Vec::new()));
    let store = RecordingStore {
        inner: MemoryStore::new(registry()),
        unsubscribed: Arc::clone(&unsubscribed),
    };

    (StoreHandle::new(store), unsubscribed)
}

/// Fixed clock stamping every test write.
#[must_use = "the clock must be used"]
pub fn fixed_clock() -> Timestamp {
    Timestamp::new(5)
}

/// Alternative fixed clock used to prove clock injection.
#[must_use = "the clock must be used"]
pub fn later_clock() -> Timestamp {
    Timestamp::new(42)
}

/// Builds a service with the fixed clock, default limits and default watch policy.
#[must_use = "the service must be used"]
pub fn api() -> Api<MemoryStore> {
    Api::new(registry(), &CODECS, store()).with_clock(fixed_clock)
}

/// Builds a service with an explicit clock, watch policy and limits.
#[must_use = "the service must be used"]
pub fn api_with(clock: fn() -> Timestamp, policy: WatchPolicy, limits: Limits) -> Api<MemoryStore> {
    Api::new(registry(), &CODECS, store())
        .with_clock(clock)
        .with_watch_policy(policy)
        .with_limits(limits)
}

/// Builds the key of the named primary test resource.
///
/// # Panics
///
/// Panics when `name` is empty or longer than the maximum name length.
#[must_use = "the key must be used"]
pub fn key(name: &str) -> Key {
    Key::new(TEST_KIND, Name::new(name).unwrap())
}

/// Builds one apply document object.
#[must_use = "the document must be applied"]
pub fn document(api_version: &str, kind: &str, name: &str, spec: Value) -> Value {
    let mut object = Map::new();
    object.insert(
        "api_version".to_owned(),
        Value::String(api_version.to_owned()),
    );
    object.insert("kind".to_owned(), Value::String(kind.to_owned()));
    object.insert("name".to_owned(), Value::String(name.to_owned()));
    object.insert("spec".to_owned(), spec);

    Value::Object(object)
}

/// Builds a JSON apply body from document objects.
///
/// # Panics
///
/// Panics when the documents cannot be serialized.
#[must_use = "the body must be applied"]
pub fn apply_body(documents: &[Value]) -> Vec<u8> {
    serde_json::to_vec(documents).unwrap()
}

/// Builds a status update body.
#[must_use = "the body must be written"]
pub fn status_body(observed_generation: u64, status: Value) -> Vec<u8> {
    let mut object = Map::new();
    object.insert(
        "observed_generation".to_owned(),
        Value::from(observed_generation),
    );
    object.insert("status".to_owned(), status);

    Value::Object(object).to_string().into_bytes()
}

/// Builds a validation error from a static field and reason.
#[must_use = "the error must be reported"]
pub fn failure(field: &'static str, reason: &'static str) -> ValidationError {
    ValidationError::new(FieldPath::new(field), Reason::new(reason))
}

/// Rejects a zero value with the `Zero` reason.
///
/// # Errors
///
/// Returns [`ValidationErrors`] when the spec is the wrong type or its value is zero.
pub fn validate(
    spec: &(dyn Any + Send + Sync),
    _context: &ValidationContext,
) -> Result<(), ValidationErrors> {
    let Some(spec) = spec.downcast_ref::<TestSpec>() else {
        return Err(ValidationErrors::from(failure("spec", "TypeMismatch")));
    };
    let mut errors = ValidationErrors::new();
    if spec.value == 0 {
        errors.push(failure("value", "Zero"));
    }

    errors.finish()
}

/// Accepts every spec of the no-status kind.
///
/// # Errors
///
/// Returns [`ValidationErrors`] when the spec is the wrong type.
pub fn accept(
    spec: &(dyn Any + Send + Sync),
    _context: &ValidationContext,
) -> Result<(), ValidationErrors> {
    if spec.downcast_ref::<NoStatusSpec>().is_some() {
        Ok(())
    } else {
        Err(ValidationErrors::from(failure("spec", "TypeMismatch")))
    }
}

/// Rejects a zero value with two distinct failures.
///
/// # Errors
///
/// Returns [`ValidationErrors`] when the spec is the wrong type or its value is zero.
pub fn validate_pair(
    spec: &(dyn Any + Send + Sync),
    _context: &ValidationContext,
) -> Result<(), ValidationErrors> {
    let Some(spec) = spec.downcast_ref::<PairSpec>() else {
        return Err(ValidationErrors::from(failure("spec", "TypeMismatch")));
    };
    let mut errors = ValidationErrors::new();
    if spec.value == 0 {
        errors.push(failure("value", "Zero"));
        errors.push(failure("value", "MustBePositive"));
    }

    errors.finish()
}

/// Sends one request on a fresh connection and collects the full response.
///
/// # Panics
///
/// Panics when the connection, request or body collection fails.
pub async fn send(
    server: &TestServer,
    method: &str,
    path: &str,
    body: Option<Vec<u8>>,
) -> HttpResponse {
    let mut client = Client::connect(server).await;
    let response = client.request(method, path, body).await;

    collect_response(response).await
}

/// Collects the status, content type and body of one response.
///
/// # Panics
///
/// Panics when the response body cannot be read.
pub async fn collect_response(response: Response<Incoming>) -> HttpResponse {
    let status = response.status();
    let content_type = response
        .headers()
        .get(hyper::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body = response.into_body().collect().await.unwrap().to_bytes();

    HttpResponse {
        status,
        content_type,
        body,
    }
}

/// Reads every NDJSON line until EOF with a per-line timeout.
///
/// # Panics
///
/// Panics when the line timeout elapses.
pub async fn read_ndjson(response: Response<Incoming>, timeout: Duration) -> Vec<String> {
    let mut stream = LineStream::new(response.into_body());
    let mut lines = Vec::new();
    while let Some(line) = stream.next_line(timeout).await {
        lines.push(line);
    }

    lines
}

fn decode_u32(value: &Value) -> Result<u32, ValidationErrors> {
    let Some(object) = value.as_object() else {
        return Err(ValidationErrors::from(failure(
            "spec",
            "expected an object",
        )));
    };
    let mut errors = ValidationErrors::new();
    reject_unknown_json(object, &["value"], &mut errors);
    let parsed = match object.get("value") {
        None => {
            errors.push(failure("value", "missing field"));
            None
        }
        Some(value) => match value.as_u64() {
            None => {
                errors.push(failure("value", "expected an integer"));
                None
            }
            Some(number) => match u32::try_from(number) {
                Ok(number) => Some(number),
                Err(_error) => {
                    errors.push(failure("value", "out of range"));
                    None
                }
            },
        },
    };

    match parsed {
        Some(value) if errors.is_empty() => Ok(value),
        _ => Err(errors),
    }
}

fn decode_ready(value: &Value) -> Result<bool, ValidationErrors> {
    let Some(object) = value.as_object() else {
        return Err(ValidationErrors::from(failure(
            "status",
            "expected an object",
        )));
    };
    let mut errors = ValidationErrors::new();
    reject_unknown_json(object, &["ready"], &mut errors);
    let ready = match object.get("ready") {
        None => {
            errors.push(failure("ready", "missing field"));
            None
        }
        Some(value) => {
            if let Some(ready) = value.as_bool() {
                Some(ready)
            } else {
                errors.push(failure("ready", "expected a boolean"));
                None
            }
        }
    };

    match ready {
        Some(ready) if errors.is_empty() => Ok(ready),
        _ => Err(errors),
    }
}

fn ready_column(_spec: &(dyn Any + Send + Sync), status: &(dyn Any + Send + Sync)) -> ColumnValue {
    let ready = status
        .downcast_ref::<TestStatus>()
        .is_some_and(|status| status.ready);

    ColumnValue::Bool(ready)
}

fn value_column(spec: &(dyn Any + Send + Sync), _status: &(dyn Any + Send + Sync)) -> ColumnValue {
    let value = spec
        .downcast_ref::<TestSpec>()
        .map_or(0, |spec| u64::from(spec.value));

    ColumnValue::Number(value)
}

fn label_column(_spec: &(dyn Any + Send + Sync), status: &(dyn Any + Send + Sync)) -> ColumnValue {
    let ready = status
        .downcast_ref::<TestStatus>()
        .is_some_and(|status| status.ready);

    ColumnValue::Text(if ready {
        Text::new("ready")
    } else {
        Text::new("pending")
    })
}

fn encode_unit_status(status: &(dyn Any + Send + Sync)) -> Option<Value> {
    status.downcast_ref::<()>().map(|_unit| Value::Null)
}

async fn next_piece(stream: &mut LineStream) -> Piece {
    if let Some(line) = pop_line(&mut stream.buffer) {
        return Piece::Line(line);
    }
    if stream.eof {
        return Piece::Eof(take_rest(&mut stream.buffer));
    }
    let frame = match stream.body.frame().await {
        Some(Ok(frame)) => frame,
        Some(Err(error)) => panic!("failed to read response body frame: {error}"),
        None => {
            stream.eof = true;

            return Piece::More;
        }
    };
    let Ok(data) = frame.into_data() else {
        return Piece::More;
    };
    stream.buffer.extend_from_slice(&data);

    Piece::More
}

fn pop_line(buffer: &mut Vec<u8>) -> Option<String> {
    let position = buffer.iter().position(|byte| *byte == b'\n')?;
    let line = buffer.drain(..=position).collect::<Vec<_>>();
    let text = String::from_utf8(line).unwrap();

    Some(text.trim_end().to_owned())
}

fn take_rest(buffer: &mut Vec<u8>) -> Option<String> {
    if buffer.is_empty() {
        return None;
    }
    let rest = core::mem::take(buffer);

    Some(String::from_utf8(rest).unwrap())
}
