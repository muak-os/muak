#![cfg(test)]

use alloc::collections::VecDeque;
use core::convert::Infallible;
use core::future::Future;
use core::time::Duration;
use std::path::{Path, PathBuf};

use http_body_util::{BodyExt as _, StreamBody};
use hyper::body::{Bytes, Frame, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use reconcile_runtime::clock::Timer;
use reconcile_runtime::feed::Config as WatchConfig;
use reconcile_runtime::{Cardinality, Config, ResolvedKind};
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_stream::wrappers::ReceiverStream;

#[macro_export]
macro_rules! timed {
    ($($body:tt)*) => {
        $crate::common::timed(async { $($body)* })
    };
}

/// Default timeout applied to test waits.
pub(crate) const TEST_TIMEOUT: Duration = Duration::from_secs(5);

/// HTTP body frame item streamed by test responses.
pub(crate) type Item = Result<Frame<Bytes>, std::io::Error>;
/// Streaming test response body.
pub(crate) type TestBody = StreamBody<ReceiverStream<Item>>;

/// Deterministic fake timer recording sleeps as delays.
#[derive(Clone)]
pub(crate) struct FakeTimer {
    now_ms: u64,
    sleeps: mpsc::UnboundedSender<u64>,
}

/// Buildable fake resource object served to runtime tests.
pub(crate) struct FakeResource {
    /// Resource API version.
    pub(crate) api_version: &'static str,
    /// Resource kind name.
    pub(crate) kind: &'static str,
    /// Resource object name.
    pub(crate) name: String,
    /// Resource UID.
    pub(crate) uid: u64,
    /// Resource version.
    pub(crate) resource_version: u64,
    /// Resource generation.
    pub(crate) generation: u64,
    /// Observed generation reported in status.
    pub(crate) observed_generation: u64,
    /// Optional deletion timestamp.
    pub(crate) deletion_timestamp: Option<u64>,
    /// Resource finalizer list.
    pub(crate) finalizers: Vec<String>,
    /// Resource spec object.
    pub(crate) spec: Value,
    /// Resource status object.
    pub(crate) status: Value,
}

/// Canned server response script for a request.
#[derive(Clone, Debug)]
pub(crate) enum Script {
    /// JSON response with status and value body.
    Json {
        /// HTTP status code.
        status: u16,
        /// JSON body value.
        body: Value,
    },
    /// Raw string response with status and body.
    Raw {
        /// HTTP status code.
        status: u16,
        /// Raw body string.
        body: String,
    },
}

/// Planned behavior for the next watch open request.
#[derive(Clone, Debug)]
pub(crate) enum WatchPlan {
    /// Opens a live watch session.
    Open,
    /// Responds with the given script instead of opening a watch.
    Response(Script),
}

/// Recorded HTTP request received by the test server.
#[derive(Clone, Debug)]
pub(crate) struct RequestRecord {
    /// HTTP method.
    pub(crate) method: String,
    /// Request path and query target.
    pub(crate) target: String,
    /// Raw request body bytes.
    pub(crate) body: Vec<u8>,
}

/// Fake HTTP/2 watch server listening on a Unix socket.
pub(crate) struct TestServer {
    path: PathBuf,
    _dir: TempDir,
    control: mpsc::UnboundedSender<Message>,
    accept_task: JoinHandle<()>,
    actor_task: JoinHandle<()>,
}

enum Message {
    Request(RequestMsg),
    Control(Control),
}

struct RequestMsg {
    method: String,
    target: String,
    body: Vec<u8>,
    reply: oneshot::Sender<ResponseSpec>,
}

enum Control {
    EnqueueWatch(WatchPlan, oneshot::Sender<()>),
    EnqueueList(Script, oneshot::Sender<()>),
    EnqueueGet(Script, oneshot::Sender<()>),
    EnqueueStatus(Script, oneshot::Sender<()>),
    EnqueueFinalizers(Script, oneshot::Sender<()>),
    EnqueueDelete(Script, oneshot::Sender<()>),
    SetCatalog {
        catalog: Value,
        reply: oneshot::Sender<()>,
    },
    AwaitWatch {
        count: usize,
        reply: oneshot::Sender<Vec<String>>,
    },
    SendWatch {
        target: String,
        line: String,
        reply: oneshot::Sender<bool>,
    },
    CloseWatch {
        target: String,
        reply: oneshot::Sender<()>,
    },
    FailWatch {
        target: String,
        reply: oneshot::Sender<()>,
    },
    WatchClosed {
        target: String,
        reply: oneshot::Sender<bool>,
    },
    Requests(oneshot::Sender<Vec<RequestRecord>>),
}

struct ResponseSpec {
    status: u16,
    content_type: &'static str,
    stream: StreamKind,
}

enum StreamKind {
    Body(Vec<u8>),
    Watch(mpsc::Receiver<Item>),
}

struct WatchSession {
    target: String,
    sender: mpsc::Sender<Item>,
}

struct Actor {
    catalog: Value,
    collections: Vec<String>,
    requests: Vec<RequestRecord>,
    watch_plans: VecDeque<WatchPlan>,
    list_scripts: VecDeque<Script>,
    get_scripts: VecDeque<Script>,
    status_scripts: VecDeque<Script>,
    finalizer_scripts: VecDeque<Script>,
    delete_scripts: VecDeque<Script>,
    watches: Vec<WatchSession>,
    watch_targets: Vec<String>,
    waiters: Vec<(usize, oneshot::Sender<Vec<String>>)>,
}

impl FakeTimer {
    /// Starts a zeroed fake timer and returns its sleep receiver.
    pub(crate) fn new() -> (Self, mpsc::UnboundedReceiver<u64>) {
        let (sleeps, receiver) = mpsc::unbounded_channel();

        (Self { now_ms: 0, sleeps }, receiver)
    }
}

impl Timer for FakeTimer {
    fn now_ms(&self) -> u64 {
        self.now_ms
    }

    async fn sleep_ms(&mut self, delay_ms: u64) {
        self.now_ms = self.now_ms.saturating_add(delay_ms);
        let _result = self.sleeps.send(delay_ms);
        tokio::task::yield_now().await;
    }
}

impl FakeResource {
    /// Builds a default Widget resource with the given name.
    pub(crate) fn widget(name: &str) -> Self {
        Self {
            api_version: "example.test/v1",
            kind: "Widget",
            name: name.to_owned(),
            uid: 1,
            resource_version: 1,
            generation: 1,
            observed_generation: 0,
            deletion_timestamp: None,
            finalizers: Vec::new(),
            spec: json!({"exists": true}),
            status: json!({}),
        }
    }

    /// Builds a default Gadget resource with the given name.
    pub(crate) fn gadget(name: &str) -> Self {
        Self {
            kind: "Gadget",
            ..Self::widget(name)
        }
    }

    /// Serializes the resource into a JSON object.
    pub(crate) fn build(self) -> Value {
        let finalizers = self
            .finalizers
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>();
        json!({
            "api_version": self.api_version,
            "kind": self.kind,
            "name": self.name,
            "uid": self.uid,
            "generation": self.generation,
            "resource_version": self.resource_version,
            "observed_generation": self.observed_generation,
            "deletion_timestamp": self.deletion_timestamp,
            "finalizers": finalizers,
            "created_at": 1_u64,
            "updated_at": self.resource_version,
            "spec": self.spec,
            "status": self.status
        })
    }
}

impl Script {
    /// Builds a 200 JSON script response.
    pub(crate) const fn ok(body: Value) -> Self {
        Self::Json { status: 200, body }
    }

    /// Builds a JSON script response with an explicit status code.
    pub(crate) const fn status(status: u16, body: Value) -> Self {
        Self::Json { status, body }
    }

    fn render(&self) -> (u16, Vec<u8>) {
        match *self {
            Self::Json {
                ref status,
                ref body,
            } => (*status, body.to_string().into_bytes()),
            Self::Raw { status, ref body } => (status, body.clone().into_bytes()),
        }
    }
}

impl TestServer {
    /// Starts the fake server on a temporary Unix socket.
    pub(crate) fn start() -> Self {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("reconcile.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let (sender, receiver) = mpsc::unbounded_channel();
        let accept_task = tokio::spawn(accept_loop(listener, sender.clone()));
        let actor_task = tokio::spawn(actor_loop(receiver));

        Self {
            path,
            _dir: dir,
            control: sender,
            accept_task,
            actor_task,
        }
    }

    /// Returns the server socket path.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    async fn ask<F, R>(&self, make: F) -> R
    where
        F: FnOnce(oneshot::Sender<R>) -> Control,
    {
        let (reply, received) = oneshot::channel();
        let _result = self.control.send(Message::Control(make(reply)));
        received.await.unwrap()
    }

    async fn ack<F: FnOnce(oneshot::Sender<()>) -> Control>(&self, make: F) {
        self.ask(make).await;
    }

    /// Queues the next watch open plan.
    pub(crate) async fn enqueue_watch(&self, plan: WatchPlan) {
        self.ack(|reply| Control::EnqueueWatch(plan, reply)).await;
    }

    /// Queues a response for the next list request.
    pub(crate) async fn enqueue_list(&self, script: Script) {
        self.ack(|reply| Control::EnqueueList(script, reply)).await;
    }

    /// Queues a response for the next get request.
    pub(crate) async fn enqueue_get(&self, script: Script) {
        self.ack(|reply| Control::EnqueueGet(script, reply)).await;
    }

    /// Queues a response for the next status update request.
    pub(crate) async fn enqueue_status(&self, script: Script) {
        self.ack(|reply| Control::EnqueueStatus(script, reply))
            .await;
    }

    /// Queues a response for the next finalizer update request.
    pub(crate) async fn enqueue_finalizers(&self, script: Script) {
        self.ack(|reply| Control::EnqueueFinalizers(script, reply))
            .await;
    }

    /// Queues a response for the next delete request.
    pub(crate) async fn enqueue_delete(&self, script: Script) {
        self.ack(|reply| Control::EnqueueDelete(script, reply))
            .await;
    }

    /// Replaces the served catalog kinds.
    pub(crate) async fn set_catalog(&self, catalog: Value) {
        self.ack(|reply| Control::SetCatalog { catalog, reply })
            .await;
    }

    /// Waits until at least the given number of watches are open and returns their targets.
    pub(crate) async fn await_watches(&self, count: usize) -> Vec<String> {
        self.ask(|reply| Control::AwaitWatch { count, reply }).await
    }

    /// Sends one raw line to a watch stream and reports success.
    pub(crate) async fn send_watch_raw(&self, target: &str, line: &str) -> bool {
        self.ask(|reply| Control::SendWatch {
            target: target.to_owned(),
            line: line.to_owned(),
            reply,
        })
        .await
    }

    /// Serializes and sends one JSON value to a watch stream.
    pub(crate) async fn send_watch(&self, target: &str, value: &Value) -> bool {
        let line = serde_json::to_string(value).unwrap();
        self.send_watch_raw(target, &line).await
    }

    /// Serializes values as newline-delimited JSON and sends them to a watch stream.
    pub(crate) async fn send_watch_batch(&self, target: &str, values: &[Value]) -> bool {
        let body = values
            .iter()
            .map(|value| serde_json::to_string(value).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        self.send_watch_raw(target, &body).await
    }

    /// Closes the watch stream for the target.
    pub(crate) async fn close_watch(&self, target: &str) {
        self.ack(|reply| Control::CloseWatch {
            target: target.to_owned(),
            reply,
        })
        .await;
    }

    /// Fails and removes the watch stream for the target.
    pub(crate) async fn fail_watch(&self, target: &str) {
        self.ack(|reply| Control::FailWatch {
            target: target.to_owned(),
            reply,
        })
        .await;
    }

    /// Reports whether the target watch stream is closed.
    pub(crate) async fn watch_closed(&self, target: &str) -> bool {
        self.ask(|reply| Control::WatchClosed {
            target: target.to_owned(),
            reply,
        })
        .await
    }

    /// Returns the recorded requests.
    pub(crate) async fn requests(&self) -> Vec<RequestRecord> {
        self.ask(Control::Requests).await
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.accept_task.abort();
        self.actor_task.abort();
    }
}

impl Actor {
    fn new() -> Self {
        let catalog = default_catalog();
        let collections = collections_from_catalog(&catalog);

        Self {
            catalog,
            collections,
            requests: Vec::new(),
            watch_plans: VecDeque::new(),
            list_scripts: VecDeque::new(),
            get_scripts: VecDeque::new(),
            status_scripts: VecDeque::new(),
            finalizer_scripts: VecDeque::new(),
            delete_scripts: VecDeque::new(),
            watches: Vec::new(),
            watch_targets: Vec::new(),
            waiters: Vec::new(),
        }
    }

    async fn handle(&mut self, message: Message) {
        match message {
            Message::Request(request) => {
                let spec = self.handle_request(&request.method, &request.target, &request.body);
                let _result = request.reply.send(spec);
            }
            Message::Control(control) => self.handle_control(control).await,
        }
    }

    fn handle_request(&mut self, method: &str, target: &str, body: &[u8]) -> ResponseSpec {
        self.requests.push(RequestRecord {
            method: method.to_owned(),
            target: target.to_owned(),
            body: body.to_vec(),
        });
        let path = target.split_once('?').map_or(target, |(path, _)| path);
        if method == "GET" && path == "/apis" {
            return script_spec(&Script::ok(self.catalog.clone()));
        }
        if method == "GET" {
            return self.route_get(path, target);
        }
        if method == "PUT" && path.ends_with("/status") {
            return pop_script(&mut self.status_scripts);
        }
        if method == "PUT" && path.ends_with("/finalizers") {
            return pop_script(&mut self.finalizer_scripts);
        }
        if method == "DELETE" {
            return pop_script(&mut self.delete_scripts);
        }
        script_spec(&not_found_script())
    }

    fn route_get(&mut self, path: &str, target: &str) -> ResponseSpec {
        if target.contains("watch=1") {
            return self.open_watch(target);
        }
        if self.collections.iter().any(|entry| entry == path) {
            return pop_script_or(&mut self.list_scripts, empty_list_script());
        }
        let is_resource = self
            .collections
            .iter()
            .any(|entry| path.starts_with(&format!("{entry}/")));
        if is_resource {
            return pop_script_or(&mut self.get_scripts, not_found_script());
        }
        script_spec(&not_found_script())
    }

    fn open_watch(&mut self, target: &str) -> ResponseSpec {
        let Some(plan) = self.watch_plans.pop_front() else {
            return self.create_watch(target);
        };
        match plan {
            WatchPlan::Open => self.create_watch(target),
            WatchPlan::Response(script) => script_spec(&script),
        }
    }

    fn create_watch(&mut self, target: &str) -> ResponseSpec {
        let (sender, receiver) = mpsc::channel(64);
        self.watches.push(WatchSession {
            target: target.to_owned(),
            sender,
        });
        self.watch_targets.push(target.to_owned());
        self.resolve_waiters();
        ResponseSpec {
            status: 200,
            content_type: "application/x-ndjson",
            stream: StreamKind::Watch(receiver),
        }
    }

    fn resolve_waiters(&mut self) {
        let count = self.watch_targets.len();
        let targets = self.watch_targets.clone();
        let waiters = core::mem::take(&mut self.waiters);
        let (ready, pending): (Vec<_>, Vec<_>) =
            waiters.into_iter().partition(|entry| count >= entry.0);
        for (_, reply) in ready {
            let _result = reply.send(targets.clone());
        }
        self.waiters = pending;
    }

    async fn handle_control(&mut self, control: Control) {
        match control {
            Control::EnqueueWatch(plan, reply) => self.push_watch(plan, reply),
            Control::EnqueueList(script, reply) => {
                self.list_scripts.push_back(script);
                let _result = reply.send(());
            }
            Control::EnqueueGet(script, reply) => {
                self.get_scripts.push_back(script);
                let _result = reply.send(());
            }
            Control::EnqueueStatus(script, reply) => {
                self.status_scripts.push_back(script);
                let _result = reply.send(());
            }
            Control::EnqueueFinalizers(script, reply) => {
                self.finalizer_scripts.push_back(script);
                let _result = reply.send(());
            }
            Control::EnqueueDelete(script, reply) => {
                self.delete_scripts.push_back(script);
                let _result = reply.send(());
            }
            Control::SetCatalog { catalog, reply } => self.set_catalog(catalog, reply),
            Control::AwaitWatch { count, reply } => self.await_watch(count, reply),
            Control::SendWatch {
                target,
                line,
                reply,
            } => self.send_watch_line(&target, &line, reply).await,
            Control::CloseWatch { target, reply } => {
                self.remove_watch(&target);
                let _result = reply.send(());
            }
            Control::FailWatch { target, reply } => self.fail_watch(&target, reply).await,
            Control::WatchClosed { target, reply } => {
                let closed = self.watch_closed(&target);
                let _result = reply.send(closed);
            }
            Control::Requests(reply) => {
                let _result = reply.send(self.requests.clone());
            }
        }
    }

    fn push_watch(&mut self, plan: WatchPlan, reply: oneshot::Sender<()>) {
        self.watch_plans.push_back(plan);
        let _result = reply.send(());
    }

    fn set_catalog(&mut self, catalog: Value, reply: oneshot::Sender<()>) {
        self.collections = collections_from_catalog(&catalog);
        self.catalog = catalog;
        let _result = reply.send(());
    }

    fn await_watch(&mut self, count: usize, reply: oneshot::Sender<Vec<String>>) {
        if self.watch_targets.len() >= count {
            let _result = reply.send(self.watch_targets.clone());
        } else {
            self.waiters.push((count, reply));
        }
    }

    async fn send_watch_line(&mut self, target: &str, line: &str, reply: oneshot::Sender<bool>) {
        let Some(sender) = self.session_sender(target) else {
            let _result = reply.send(false);
            return;
        };
        let frame = Frame::data(Bytes::from(format!("{line}\n")));
        let sent = sender.send(Ok(frame)).await.is_ok();
        let _result = reply.send(sent);
    }

    fn session_sender(&mut self, target: &str) -> Option<&mut mpsc::Sender<Item>> {
        self.watches
            .iter_mut()
            .rev()
            .find(|session| session.target == target)
            .map(|session| &mut session.sender)
    }

    async fn fail_watch(&mut self, target: &str, reply: oneshot::Sender<()>) {
        if let Some(sender) = self.session_sender(target) {
            let frame = Err(std::io::Error::other("test transport failure"));
            let _result = sender.send(frame).await;
        }
        self.remove_watch(target);
        let _result = reply.send(());
    }

    fn watch_closed(&self, target: &str) -> bool {
        self.watches
            .iter()
            .rev()
            .find(|session| session.target == target)
            .is_none_or(|session| session.sender.is_closed())
    }

    fn remove_watch(&mut self, target: &str) {
        if let Some(index) = self
            .watches
            .iter()
            .rposition(|session| session.target == target)
        {
            self.watches.swap_remove(index);
        }
    }
}

/// Runs a future under the default test timeout.
pub(crate) async fn timed<F: Future>(future: F) -> F::Output {
    tokio::time::timeout(TEST_TIMEOUT, future).await.unwrap()
}

/// Polls until at least the minimum number of requests are recorded.
pub(crate) async fn wait_for_requests(server: &TestServer, minimum: usize) -> Vec<RequestRecord> {
    loop {
        let requests = server.requests().await;
        if requests.len() >= minimum {
            return requests;
        }
        tokio::task::yield_now().await;
    }
}

/// Polls until the target watch stream is closed.
pub(crate) async fn wait_for_watch_closed(server: &TestServer, target: &str) {
    loop {
        if server.watch_closed(target).await {
            return;
        }
        tokio::task::yield_now().await;
    }
}

/// Drains recorded fake timer sleeps.
pub(crate) fn drain_sleeps(receiver: &mut mpsc::UnboundedReceiver<u64>) -> Vec<u64> {
    let mut delays = Vec::new();
    while let Ok(delay) = receiver.try_recv() {
        delays.push(delay);
    }

    delays
}

/// Returns the resolved Widget kind metadata.
pub(crate) fn widget_kind() -> ResolvedKind {
    ResolvedKind {
        api_version: "example.test/v1".to_owned(),
        kind: "Widget".to_owned(),
        plural: "widgets".to_owned(),
        singular: "widget".to_owned(),
        short_names: vec!["wd".to_owned()],
        status: true,
        conditions: true,
        cardinality: Cardinality::Many,
        print_columns: vec!["Ready".to_owned()],
    }
}

/// Returns the resolved Gadget kind metadata.
pub(crate) fn gadget_kind() -> ResolvedKind {
    ResolvedKind {
        api_version: "example.test/v1".to_owned(),
        kind: "Gadget".to_owned(),
        plural: "gadgets".to_owned(),
        singular: "gadget".to_owned(),
        short_names: vec!["gd".to_owned()],
        status: true,
        conditions: false,
        cardinality: Cardinality::Many,
        print_columns: Vec::new(),
    }
}

/// Returns the controller and executor runtime configuration shared by tests.
pub(crate) fn runtime_config() -> Config {
    Config {
        queue_capacity: 8,
        base_delay_ms: 100,
        max_delay_ms: 250,
        max_attempts: None,
        conflict_rate_per_sec: 10,
        conflict_burst: 10,
        watch: WatchConfig {
            base_delay_ms: 100,
            max_delay_ms: 5000,
        },
    }
}

/// Returns the watcher reconnect configuration shared by feed tests.
pub(crate) fn watch_config() -> WatchConfig {
    WatchConfig {
        base_delay_ms: 100,
        max_delay_ms: 250,
    }
}

/// Parses a recorded request body as JSON.
pub(crate) fn request_json(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap()
}

/// Builds a watch event object wrapping a resource value.
pub(crate) fn event(event_type: &str, resource: Value) -> Value {
    let mut object = Map::new();
    object.insert(String::from("type"), Value::from(event_type));
    object.insert(String::from("resource"), resource);

    Value::Object(object)
}

/// Builds a bookmark watch event.
pub(crate) fn bookmark(resource_version: u64) -> Value {
    json!({"type": "bookmark", "resource_version": resource_version})
}

/// Builds a default Widget resource value with the given name and version.
pub(crate) fn resource_value(name: &str, resource_version: u64) -> Value {
    let mut resource = FakeResource::widget(name);
    resource.resource_version = resource_version;
    resource.build()
}

/// Builds an event for a resource produced by the given kind factory.
pub(crate) fn resource_event(
    event_type: &str,
    kind_factory: fn(&str) -> FakeResource,
    name: &str,
    resource_version: u64,
) -> Value {
    let mut resource = kind_factory(name);
    resource.resource_version = resource_version;
    event(event_type, resource.build())
}

/// Builds a Widget watch event with the given version.
pub(crate) fn widget_event(event_type: &str, name: &str, resource_version: u64) -> Value {
    resource_event(event_type, FakeResource::widget, name, resource_version)
}

/// Returns the default test catalog JSON.
pub(crate) fn default_catalog() -> Value {
    json!({
        "kinds": [
            {
                "api_version": "example.test/v1",
                "kind": "Widget",
                "plural": "widgets",
                "singular": "widget",
                "short_names": ["wd"],
                "status": true,
                "conditions": true,
                "cardinality": "many",
                "print_columns": ["Ready"]
            },
            {
                "api_version": "example.test/v1",
                "kind": "Gadget",
                "plural": "gadgets",
                "singular": "gadget",
                "short_names": ["gd"],
                "status": true,
                "conditions": false,
                "cardinality": "many",
                "print_columns": []
            }
        ]
    })
}

fn collections_from_catalog(catalog: &Value) -> Vec<String> {
    let Some(entries) = catalog.get("kinds").and_then(Value::as_array) else {
        return Vec::new();
    };

    entries
        .iter()
        .filter_map(|entry| {
            let api_version = entry.get("api_version").and_then(Value::as_str)?;
            let plural = entry.get("plural").and_then(Value::as_str)?;
            Some(format!("/apis/{api_version}/{plural}"))
        })
        .collect()
}

fn empty_list_script() -> Script {
    Script::ok(json!({"items": [], "resource_version": 0_u64}))
}

fn not_found_script() -> Script {
    Script::status(
        404,
        json!({"reason": "NotFound", "message": "resource not found"}),
    )
}

fn pop_script(scripts: &mut VecDeque<Script>) -> ResponseSpec {
    let script = scripts.pop_front().unwrap_or_else(not_found_script);

    script_spec(&script)
}

fn pop_script_or(scripts: &mut VecDeque<Script>, fallback: Script) -> ResponseSpec {
    let script = scripts.pop_front().unwrap_or(fallback);

    script_spec(&script)
}

fn script_spec(script: &Script) -> ResponseSpec {
    let (status, body) = script.render();

    ResponseSpec {
        status,
        content_type: "application/json",
        stream: StreamKind::Body(body),
    }
}

async fn actor_loop(mut receiver: mpsc::UnboundedReceiver<Message>) {
    let mut actor = Actor::new();
    while let Some(message) = receiver.recv().await {
        actor.handle(message).await;
    }
}

async fn accept_loop(listener: UnixListener, sender: mpsc::UnboundedSender<Message>) {
    while let Ok((stream, _addr)) = listener.accept().await {
        let sender = sender.clone();
        tokio::spawn(async move {
            serve_connection(stream, sender).await;
        });
    }
}

async fn serve_connection(stream: UnixStream, sender: mpsc::UnboundedSender<Message>) {
    let io = TokioIo::new(stream);
    let service = service_fn(move |request| handle_http(sender.clone(), request));
    let _result = http2::Builder::new(TokioExecutor::new())
        .serve_connection(io, service)
        .await;
}

async fn handle_http(
    sender: mpsc::UnboundedSender<Message>,
    request: Request<Incoming>,
) -> Result<Response<TestBody>, Infallible> {
    let method = request.method().as_str().to_owned();
    let target = request
        .uri()
        .path_and_query()
        .map_or_else(|| String::from("/"), |value| value.as_str().to_owned());
    let body = match request.into_body().collect().await {
        Ok(collected) => collected.to_bytes().to_vec(),
        Err(_) => Vec::new(),
    };
    let (reply, received) = oneshot::channel();
    let message = Message::Request(RequestMsg {
        method,
        target,
        body,
        reply,
    });
    let _result = sender.send(message);
    let spec = received
        .await
        .unwrap_or_else(|_| script_spec(&not_found_script()));

    Ok(build_response(spec))
}

fn build_response(spec: ResponseSpec) -> Response<TestBody> {
    let receiver = match spec.stream {
        StreamKind::Watch(receiver) => receiver,
        StreamKind::Body(body) => {
            let (sender, receiver) = mpsc::channel(1);
            let frame = Frame::data(Bytes::from(body));
            let _result = sender.try_send(Ok(frame));
            receiver
        }
    };
    let mut response = Response::new(StreamBody::new(ReceiverStream::new(receiver)));
    *response.status_mut() =
        StatusCode::from_u16(spec.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(spec.content_type));

    response
}
