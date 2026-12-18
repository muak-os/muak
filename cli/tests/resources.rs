//! Resource command integration tests against a fake HTTP/2 Unix socket server.

#![cfg(test)]

extern crate alloc;

use alloc::sync::Arc;
use core::convert::Infallible;
use core::time::Duration;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Mutex;

use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::{UnixListener, UnixStream};
use tokio::task::JoinHandle;

const TEST_TIMEOUT: Duration = Duration::from_secs(5);
const API_VERSION: &str = "network.muak.dev/v1alpha1";

type TestBody = Full<Bytes>;

struct TestServer {
    path: PathBuf,
    _dir: TempDir,
    task: JoinHandle<()>,
}

impl TestServer {
    fn start<F>(handler: F) -> Self
    where
        F: Fn(&str, &str, Option<&str>, &[u8]) -> Response<TestBody>
            + Clone
            + Send
            + Sync
            + 'static,
    {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("reconciled.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let task = tokio::spawn(accept_loop(listener, handler));

        Self {
            path,
            _dir: dir,
            task,
        }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn accept_loop<F>(listener: UnixListener, handler: F)
where
    F: Fn(&str, &str, Option<&str>, &[u8]) -> Response<TestBody> + Clone + Send + Sync + 'static,
{
    while let Ok((stream, _addr)) = listener.accept().await {
        let handler = handler.clone();
        tokio::spawn(serve_connection(stream, handler));
    }
}

async fn serve_connection<F>(stream: UnixStream, handler: F)
where
    F: Fn(&str, &str, Option<&str>, &[u8]) -> Response<TestBody> + Clone + Send + Sync + 'static,
{
    let io = TokioIo::new(stream);
    let service = service_fn(move |request| service_call(handler.clone(), request));
    let _result = http2::Builder::new(TokioExecutor::new())
        .serve_connection(io, service)
        .await;
}

async fn service_call<F>(
    handler: F,
    request: Request<Incoming>,
) -> Result<Response<TestBody>, Infallible>
where
    F: Fn(&str, &str, Option<&str>, &[u8]) -> Response<TestBody>,
{
    Ok(dispatch(&handler, request).await)
}

async fn dispatch<F>(handler: &F, request: Request<Incoming>) -> Response<TestBody>
where
    F: Fn(&str, &str, Option<&str>, &[u8]) -> Response<TestBody>,
{
    let method = request.method().as_str().to_owned();
    let target = request
        .uri()
        .path_and_query()
        .map_or_else(|| String::from("/"), |value| value.as_str().to_owned());
    let content_type = request
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body = request.into_body().collect().await.map_or_else(
        |_error| Vec::new(),
        |collected| collected.to_bytes().to_vec(),
    );

    handler(&method, &target, content_type.as_deref(), &body)
}

fn json_response(status: StatusCode, value: &Value) -> Response<TestBody> {
    text_response(status, "application/json", &value.to_string())
}

fn text_response(status: StatusCode, content_type: &'static str, body: &str) -> Response<TestBody> {
    let mut response = Response::new(Full::new(Bytes::from(body.to_owned())));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(content_type));

    response
}

fn catalog_value() -> Value {
    json!({
        "kinds": [{
            "api_version": API_VERSION,
            "kind": "Link",
            "plural": "links",
            "singular": "link",
            "short_names": ["ln"],
            "status": true,
            "conditions": true,
            "print_columns": ["Ready", "Admin"],
        }],
    })
}

fn base_command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_muakctl"));
    command
        .env("NO_COLOR", "1")
        .env_remove("FORCE_COLOR")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("MUAK_CONTEXT")
        .env_remove("MUAK_RECONCILE_SOCKET");

    command
}

async fn output_of(mut command: Command) -> Output {
    tokio::time::timeout(
        TEST_TIMEOUT,
        tokio::task::spawn_blocking(move || command.output()),
    )
    .await
    .expect("muakctl timed out")
    .expect("join muakctl")
    .expect("run muakctl")
}

async fn cli(socket: &Path, args: &[&str]) -> Output {
    let mut command = base_command();
    command.arg("--socket").arg(socket).args(args);

    output_of(command).await
}

async fn cli_with_socket_env(socket: &Path, args: &[&str]) -> Output {
    let mut command = base_command();
    command.args(args).env("MUAK_RECONCILE_SOCKET", socket);

    output_of(command).await
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_list_follows_pagination_and_get_single_renders_columns() {
    tokio::time::timeout(
        TEST_TIMEOUT,
        get_list_follows_pagination_and_get_single_renders_columns_case(),
    )
    .await
    .unwrap();
}

async fn get_list_follows_pagination_and_get_single_renders_columns_case() {
    // ARRANGE
    let server = TestServer::start(
        |method, target, _content_type, _body| match (method, target) {
            ("GET", "/apis") => json_response(StatusCode::OK, &catalog_value()),
            ("GET", "/apis/network.muak.dev/v1alpha1/links?limit=100&columns=1") => json_response(
                StatusCode::OK,
                &json!({
                    "items": [
                        {
                            "name": "link000",
                            "columns": [
                                { "name": "Ready", "value": true },
                                { "name": "Admin", "value": false },
                            ],
                        },
                        {
                            "name": "link001",
                            "columns": [
                                { "name": "Ready", "value": false },
                                { "name": "Admin", "value": null },
                            ],
                        },
                    ],
                    "resource_version": 3_u64,
                    "continue": "link001",
                }),
            ),
            (
                "GET",
                "/apis/network.muak.dev/v1alpha1/links?limit=100&columns=1&continue=link001",
            ) => json_response(
                StatusCode::OK,
                &json!({
                    "items": [{
                        "name": "link002",
                        "columns": [
                            { "name": "Ready", "value": true },
                            { "name": "Admin", "value": true },
                        ],
                    }],
                    "resource_version": 3_u64,
                }),
            ),
            ("GET", "/apis/network.muak.dev/v1alpha1/links/link000?columns=1") => json_response(
                StatusCode::OK,
                &json!({
                    "name": "link000",
                    "columns": [
                        { "name": "Ready", "value": true },
                        { "name": "Admin", "value": false },
                    ],
                }),
            ),
            _ => json_response(
                StatusCode::NOT_FOUND,
                &json!({ "reason": "NotFound", "message": target }),
            ),
        },
    );

    // ACT
    let listed = cli(server.path(), &["get", "links"]).await;
    let single = cli(server.path(), &["get", "ln", "link000"]).await;

    // ASSERT
    assert!(listed.status.success(), "stderr: {}", stderr(&listed));
    let list_output = stdout(&listed);
    for expected in ["NAME", "READY", "ADMIN", "link000", "link001", "link002"] {
        assert!(list_output.contains(expected), "missing {expected}");
    }
    let row = list_output
        .lines()
        .find(|line| line.contains("link001"))
        .expect("row for link001");
    assert_eq!(
        row.split_whitespace().collect::<Vec<_>>(),
        ["link001", "false", "-"]
    );
    assert!(single.status.success(), "stderr: {}", stderr(&single));
    let single_output = stdout(&single);
    let single_row = single_output
        .lines()
        .find(|line| line.contains("link000"))
        .expect("row for link000");
    assert_eq!(
        single_row.split_whitespace().collect::<Vec<_>>(),
        ["link000", "true", "false"]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_empty_list_warns_and_unknown_resource_stops_before_resource_requests() {
    tokio::time::timeout(
        TEST_TIMEOUT,
        get_empty_list_warns_and_unknown_resource_stops_before_resource_requests_case(),
    )
    .await
    .unwrap();
}

async fn get_empty_list_warns_and_unknown_resource_stops_before_resource_requests_case() {
    // ARRANGE
    let seen = Arc::new(Mutex::new(Vec::new()));
    let handler_seen = Arc::clone(&seen);
    let server = TestServer::start(move |method, target, _content_type, _body| {
        handler_seen.lock().unwrap().push(target.to_owned());
        match (method, target) {
            ("GET", "/apis") => json_response(StatusCode::OK, &catalog_value()),
            ("GET", "/apis/network.muak.dev/v1alpha1/links?limit=100&columns=1") => json_response(
                StatusCode::OK,
                &json!({ "items": [], "resource_version": 1_u64 }),
            ),
            _ => json_response(
                StatusCode::NOT_FOUND,
                &json!({ "reason": "NotFound", "message": target }),
            ),
        }
    });

    // ACT
    let empty = cli(server.path(), &["get", "links"]).await;
    seen.lock().unwrap().clear();
    let unknown = cli(server.path(), &["get", "widgets"]).await;

    // ASSERT
    assert!(empty.status.success(), "stderr: {}", stderr(&empty));
    assert!(stdout(&empty).contains("No links found"));
    assert!(!unknown.status.success());
    assert!(stderr(&unknown).contains("unknown resource 'widgets'"));
    assert_eq!(*seen.lock().unwrap(), ["/apis"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn apply_posts_raw_toml_with_content_type_and_prints_changes_in_response_order() {
    tokio::time::timeout(
        TEST_TIMEOUT,
        apply_posts_raw_toml_with_content_type_and_prints_changes_in_response_order_case(),
    )
    .await
    .unwrap();
}

async fn apply_posts_raw_toml_with_content_type_and_prints_changes_in_response_order_case() {
    // ARRANGE
    let captured = Arc::new(Mutex::new(Vec::new()));
    let handler_captured = Arc::clone(&captured);
    let server = TestServer::start(move |method, target, content_type, body| {
        handler_captured.lock().unwrap().push((
            method.to_owned(),
            target.to_owned(),
            content_type.map(str::to_owned),
            body.to_vec(),
        ));
        match (method, target) {
            ("POST", "/apply") => json_response(
                StatusCode::OK,
                &json!({
                    "created": [
                        { "api_version": API_VERSION, "kind": "Link", "name": "linka" },
                        { "api_version": API_VERSION, "kind": "Link", "name": "linkb" },
                    ],
                    "updated": [
                        { "api_version": API_VERSION, "kind": "Link", "name": "linkc" },
                    ],
                    "deleted": [],
                    "resource_version": 4_u64,
                }),
            ),
            _ => json_response(
                StatusCode::NOT_FOUND,
                &json!({ "reason": "NotFound", "message": target }),
            ),
        }
    });
    let dir = TempDir::new().unwrap();
    let input = dir.path().join("resources.toml");
    let raw = format!(
        "api_version = \"{API_VERSION}\"\n\n[[link]]\nname = \"linka\"\ntype = \"dummy\"\nmtu = 1500\n\n[[ln]]\nname = \"linkb\"\ntype = \"dummy\"\n"
    );
    std::fs::write(&input, &raw).unwrap();

    // ACT
    let applied = cli(
        server.path(),
        &["apply", "-f", input.to_str().expect("input path")],
    )
    .await;

    // ASSERT
    assert!(applied.status.success(), "stderr: {}", stderr(&applied));
    assert_eq!(
        stdout(&applied).lines().collect::<Vec<_>>(),
        [
            "created Link/linka",
            "created Link/linkb",
            "updated Link/linkc",
        ]
    );
    let requests = captured.lock().unwrap();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.0, "POST");
    assert_eq!(request.1, "/apply");
    assert_eq!(request.2.as_deref(), Some("application/toml"));
    assert_eq!(request.3, raw.as_bytes());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn apply_invalid_envelope_reports_document_and_field_errors() {
    tokio::time::timeout(
        TEST_TIMEOUT,
        apply_invalid_envelope_reports_document_and_field_errors_case(),
    )
    .await
    .unwrap();
}

async fn apply_invalid_envelope_reports_document_and_field_errors_case() {
    // ARRANGE
    let seen = Arc::new(Mutex::new(Vec::new()));
    let handler_seen = Arc::clone(&seen);
    let server = TestServer::start(move |method, target, _content_type, _body| {
        handler_seen.lock().unwrap().push(target.to_owned());
        match (method, target) {
            ("POST", "/apply") => json_response(
                StatusCode::UNPROCESSABLE_ENTITY,
                &json!({
                    "reason": "Invalid",
                    "message": "Link muak-dummy0: mtu: OutOfRange",
                    "details": {
                        "document": "Link muak-dummy0",
                        "errors": [{ "field": "mtu", "reason": "OutOfRange" }],
                    },
                }),
            ),
            _ => json_response(StatusCode::NOT_FOUND, &json!({ "reason": "NotFound" })),
        }
    });
    let dir = TempDir::new().unwrap();
    let input = dir.path().join("resources.toml");
    std::fs::write(
        &input,
        format!("api_version = \"{API_VERSION}\"\n\n[[link]]\nname = \"muak-dummy0\"\nmtu = 100\n"),
    )
    .unwrap();

    // ACT
    let applied = cli(
        server.path(),
        &["apply", "-f", input.to_str().expect("input path")],
    )
    .await;

    // ASSERT
    assert!(!applied.status.success());
    let error = stderr(&applied);
    assert!(error.contains("Invalid"), "{error}");
    assert!(error.contains("document: Link muak-dummy0"), "{error}");
    assert!(error.contains("mtu: OutOfRange"), "{error}");
    assert_eq!(*seen.lock().unwrap(), ["/apply"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn apply_missing_file_reports_path_without_posting() {
    tokio::time::timeout(
        TEST_TIMEOUT,
        apply_missing_file_reports_path_without_posting_case(),
    )
    .await
    .unwrap();
}

async fn apply_missing_file_reports_path_without_posting_case() {
    // ARRANGE
    let seen = Arc::new(Mutex::new(Vec::new()));
    let handler_seen = Arc::clone(&seen);
    let server = TestServer::start(move |_method, target, _content_type, _body| {
        handler_seen.lock().unwrap().push(target.to_owned());
        json_response(StatusCode::OK, &catalog_value())
    });
    let dir = TempDir::new().unwrap();
    let missing = dir.path().join("missing.toml");
    let missing_text = missing.display().to_string();

    // ACT
    let applied = cli(
        server.path(),
        &["apply", "-f", missing.to_str().expect("input path")],
    )
    .await;

    // ASSERT
    assert!(!applied.status.success());
    let error = stderr(&applied);
    assert!(error.contains(&missing_text), "{error}");
    assert_eq!(
        error.matches(&missing_text).count(),
        1,
        "duplicate path in {error}"
    );
    assert!(error.contains("failed to read"), "{error}");
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn describe_renders_metadata_pretty_spec_status_and_conditions() {
    tokio::time::timeout(
        TEST_TIMEOUT,
        describe_renders_metadata_pretty_spec_status_and_conditions_case(),
    )
    .await
    .unwrap();
}

async fn describe_renders_metadata_pretty_spec_status_and_conditions_case() {
    // ARRANGE
    let server = TestServer::start(
        |method, target, _content_type, _body| match (method, target) {
            ("GET", "/apis") => json_response(StatusCode::OK, &catalog_value()),
            ("GET", "/apis/network.muak.dev/v1alpha1/links/muak-dummy0") => json_response(
                StatusCode::OK,
                &json!({
                    "api_version": API_VERSION,
                    "kind": "Link",
                    "name": "muak-dummy0",
                    "uid": 7_u64,
                    "generation": 1_u64,
                    "resource_version": 4_u64,
                    "observed_generation": 1_u64,
                    "deletion_timestamp": null,
                    "finalizers": ["muak.dev/link"],
                    "created_at": 10_u64,
                    "updated_at": 11_u64,
                    "spec": { "type": "dummy", "mtu": 1500_u32 },
                    "status": {
                        "ready": true,
                        "conditions": [{
                            "type": "Ready",
                            "status": "True",
                            "reason": "Ready",
                            "message": "link is ready",
                            "observed_generation": 1_u64,
                            "last_transition_time": 11_u64,
                        }],
                    },
                }),
            ),
            _ => json_response(
                StatusCode::NOT_FOUND,
                &json!({ "reason": "NotFound", "message": target }),
            ),
        },
    );

    // ACT
    let described = cli(server.path(), &["describe", "link", "muak-dummy0"]).await;

    // ASSERT
    assert!(described.status.success(), "stderr: {}", stderr(&described));
    let output = stdout(&described);
    for expected in [
        "FIELD",
        "VALUE",
        "NAME",
        "KIND",
        "API_VERSION",
        "UID",
        "GENERATION",
        "RESOURCE_VERSION",
        "OBSERVED_GENERATION",
        "CREATED_AT",
        "UPDATED_AT",
        "FINALIZERS",
        "muak.dev/link",
        "Spec",
        "Status",
        "Conditions",
        "TYPE",
        "STATUS",
        "REASON",
        "MESSAGE",
        "LAST_TRANSITION_TIME",
        "Ready",
        "True",
        "link is ready",
    ] {
        assert!(output.contains(expected), "missing {expected}");
    }
    assert!(output.contains("\"type\": \"dummy\""));
    assert!(!output.contains("DELETION_TIMESTAMP"));
    assert!(!output.contains("Journal"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn describe_without_conditions_reports_none() {
    tokio::time::timeout(
        TEST_TIMEOUT,
        describe_without_conditions_reports_none_case(),
    )
    .await
    .unwrap();
}

async fn describe_without_conditions_reports_none_case() {
    // ARRANGE
    let server = TestServer::start(
        |method, target, _content_type, _body| match (method, target) {
            ("GET", "/apis") => json_response(StatusCode::OK, &catalog_value()),
            ("GET", "/apis/network.muak.dev/v1alpha1/links/muak-dummy0") => json_response(
                StatusCode::OK,
                &json!({
                    "api_version": API_VERSION,
                    "kind": "Link",
                    "name": "muak-dummy0",
                    "uid": 7_u64,
                    "generation": 1_u64,
                    "resource_version": 4_u64,
                    "observed_generation": 0_u64,
                    "deletion_timestamp": null,
                    "finalizers": [],
                    "created_at": 10_u64,
                    "updated_at": 10_u64,
                    "spec": { "type": "dummy" },
                    "status": {},
                }),
            ),
            _ => json_response(
                StatusCode::NOT_FOUND,
                &json!({ "reason": "NotFound", "message": target }),
            ),
        },
    );

    // ACT
    let described = cli(server.path(), &["describe", "links", "muak-dummy0"]).await;

    // ASSERT
    assert!(described.status.success(), "stderr: {}", stderr(&described));
    let output = stdout(&described);
    assert!(output.contains("No conditions"));
    assert!(output.contains("FINALIZERS"));
    assert!(output.contains("Status"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watch_echoes_raw_ndjson_lines_and_surfaces_stream_errors() {
    tokio::time::timeout(
        TEST_TIMEOUT,
        watch_echoes_raw_ndjson_lines_and_surfaces_stream_errors_case(),
    )
    .await
    .unwrap();
}

async fn watch_echoes_raw_ndjson_lines_and_surfaces_stream_errors_case() {
    // ARRANGE
    let server = TestServer::start(
        |method, target, _content_type, _body| match (method, target) {
            ("GET", "/apis") => json_response(StatusCode::OK, &catalog_value()),
            ("GET", "/apis/network.muak.dev/v1alpha1/links?watch=1&from=0") => text_response(
                StatusCode::OK,
                "application/x-ndjson",
                "{\"type\":\"added\",\"resource\":{\"name\":\"link000\"}}\n{\"type\":\"bookmark\",\"resource_version\":1}\n",
            ),
            _ => json_response(StatusCode::NOT_FOUND, &json!({ "reason": "NotFound" })),
        },
    );
    let error_server =
        TestServer::start(
            |method, target, _content_type, _body| match (method, target) {
                ("GET", "/apis") => json_response(StatusCode::OK, &catalog_value()),
                ("GET", "/apis/network.muak.dev/v1alpha1/links?watch=1&from=0") => json_response(
                    StatusCode::GONE,
                    &json!({ "reason": "Gone", "message": "too old" }),
                ),
                _ => json_response(StatusCode::NOT_FOUND, &json!({ "reason": "NotFound" })),
            },
        );

    // ACT
    let watched = cli(server.path(), &["watch", "links"]).await;
    let gone = cli(error_server.path(), &["watch", "ln"]).await;

    // ASSERT
    assert!(watched.status.success(), "stderr: {}", stderr(&watched));
    assert_eq!(
        stdout(&watched),
        "{\"type\":\"added\",\"resource\":{\"name\":\"link000\"}}\n{\"type\":\"bookmark\",\"resource_version\":1}\n"
    );
    assert!(!gone.status.success());
    let error = stderr(&gone);
    assert!(error.contains("Gone"), "{error}");
    assert!(error.contains("too old"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delete_prints_deleted_identity_without_preconditions() {
    tokio::time::timeout(
        TEST_TIMEOUT,
        delete_prints_deleted_identity_without_preconditions_case(),
    )
    .await
    .unwrap();
}

async fn delete_prints_deleted_identity_without_preconditions_case() {
    // ARRANGE
    let server = TestServer::start(
        |method, target, _content_type, _body| match (method, target) {
            ("GET", "/apis") => json_response(StatusCode::OK, &catalog_value()),
            ("DELETE", "/apis/network.muak.dev/v1alpha1/links/muak-dummy0") => json_response(
                StatusCode::OK,
                &json!({
                    "api_version": API_VERSION,
                    "kind": "Link",
                    "name": "muak-dummy0",
                }),
            ),
            _ => json_response(
                StatusCode::NOT_FOUND,
                &json!({ "reason": "NotFound", "message": target }),
            ),
        },
    );

    // ACT
    let deleted = cli(server.path(), &["delete", "link", "muak-dummy0"]).await;

    // ASSERT
    assert!(deleted.status.success(), "stderr: {}", stderr(&deleted));
    assert_eq!(
        stdout(&deleted).lines().collect::<Vec<_>>(),
        ["deleted Link/muak-dummy0"]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn socket_env_override_is_used_and_connection_errors_include_the_path() {
    tokio::time::timeout(
        TEST_TIMEOUT,
        socket_env_override_is_used_and_connection_errors_include_the_path_case(),
    )
    .await
    .unwrap();
}

async fn socket_env_override_is_used_and_connection_errors_include_the_path_case() {
    // ARRANGE
    let server = TestServer::start(
        |method, target, _content_type, _body| match (method, target) {
            ("GET", "/apis") => json_response(StatusCode::OK, &catalog_value()),
            ("GET", "/apis/network.muak.dev/v1alpha1/links?limit=100&columns=1") => json_response(
                StatusCode::OK,
                &json!({
                    "items": [{
                        "name": "link000",
                        "columns": [
                            { "name": "Ready", "value": true },
                            { "name": "Admin", "value": true },
                        ],
                    }],
                    "resource_version": 1_u64,
                }),
            ),
            _ => json_response(StatusCode::NOT_FOUND, &json!({ "reason": "NotFound" })),
        },
    );
    let dir = TempDir::new().unwrap();
    let missing = dir.path().join("missing.sock");

    // ACT
    let listed = cli_with_socket_env(server.path(), &["get", "links"]).await;
    let failed = cli(&missing, &["get", "links"]).await;

    // ASSERT
    assert!(listed.status.success(), "stderr: {}", stderr(&listed));
    assert!(stdout(&listed).contains("link000"));
    assert!(!failed.status.success());
    let error = stderr(&failed);
    let path = missing.display().to_string();
    assert!(error.contains(&path), "missing path in {error}");
    assert_eq!(error.matches(&path).count(), 1, "duplicate path in {error}");
}
