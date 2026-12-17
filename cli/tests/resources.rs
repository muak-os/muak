//! Resource command integration tests against an in-process reconciled daemon.

#![cfg(test)]

extern crate alloc;

use alloc::sync::Arc;
use core::fmt::Write as _;
use core::time::Duration;
use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;

use reconcile_api::api::monotonic_now;
use reconcile_api_unix::Server;
use reconcile_store::store::Precondition;
use reconciled::{build_api, prepare_socket};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::task::JoinHandle;

const LINK_TOML: &str = "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"muak-dummy0\"\ntype = \"dummy\"\nup = true\nmtu = 1500\n";

struct ChildGuard(std::process::Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        ignore(self.0.kill());
        ignore(self.0.wait());
    }
}

fn ignore<T>(_result: std::io::Result<T>) {}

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

fn cli(socket: &Path, args: &[&str]) -> Output {
    base_command()
        .arg("--socket")
        .arg(socket)
        .args(args)
        .output()
        .expect("run muakctl")
}

fn cli_with_socket_env(socket: &Path, args: &[&str]) -> Output {
    base_command()
        .args(args)
        .env("MUAK_RECONCILE_SOCKET", socket)
        .output()
        .expect("run muakctl")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn start_daemon(resources: Option<&str>) -> (TempDir, PathBuf, JoinHandle<std::io::Result<()>>) {
    let dir = TempDir::new().unwrap();
    let resources_path = dir.path().join("resources.toml");
    if let Some(source) = resources {
        std::fs::write(&resources_path, source).unwrap();
    }
    let socket = dir.path().join("run/reconciled.sock");
    let api = build_api(&resources_path, monotonic_now).unwrap();
    prepare_socket(&socket).unwrap();
    let server = Server::bind(&socket, Arc::new(api)).unwrap();
    let handle = tokio::spawn(server.serve());

    (dir, socket, handle)
}

fn spawn_watch(
    socket: &Path,
) -> (
    ChildGuard,
    mpsc::Receiver<String>,
    std::thread::JoinHandle<()>,
) {
    let mut child = base_command()
        .arg("--socket")
        .arg(socket)
        .args(["watch", "links"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn watch");
    let stdout = child.stdout.take().expect("watch stdout");
    let (sender, receiver) = mpsc::channel();
    let reader = std::thread::spawn(move || forward_lines(stdout, &sender));

    (ChildGuard(child), receiver, reader)
}

fn forward_lines(stdout: std::process::ChildStdout, sender: &mpsc::Sender<String>) {
    let reader = std::io::BufReader::new(stdout);
    for line in reader.lines().map_while(Result::ok) {
        if sender.send(line).is_err() {
            break;
        }
    }
}

fn next_event(receiver: &mpsc::Receiver<String>) -> Value {
    loop {
        let line = receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("watch event timed out");
        let value: Value = serde_json::from_str(&line).expect("watch line is JSON");
        if value.get("type").and_then(Value::as_str) == Some("bookmark") {
            continue;
        }

        return value;
    }
}

fn ready_status_body() -> String {
    json!({
        "observed_generation": 1_u64,
        "status": {
            "ready": true,
            "admin": true,
            "mtu": 1500_u32,
            "conditions": [{
                "type": "Ready",
                "status": "True",
                "reason": "Ready",
                "message": "link is ready",
                "observed_generation": 1_u64,
                "last_transition_time": 7_u64
            }]
        }
    })
    .to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn apply_get_describe_delete_loop() {
    // ARRANGE
    let dir = TempDir::new().unwrap();
    let resources_path = dir.path().join("resources.toml");
    let socket = dir.path().join("run/reconciled.sock");
    let api = Arc::new(build_api(&resources_path, monotonic_now).unwrap());
    prepare_socket(&socket).unwrap();
    let server = Server::bind(&socket, Arc::clone(&api)).unwrap();
    let handle = tokio::spawn(server.serve());
    let input = dir.path().join("input.toml");
    std::fs::write(&input, LINK_TOML).unwrap();

    // ACT
    let applied = cli(&socket, &["apply", "-f", input.to_str().unwrap()]);
    let listed = cli(&socket, &["get", "links"]);
    let body = ready_status_body();
    api.update_status(
        "muak.dev/v1",
        "links",
        "muak-dummy0",
        Precondition::default(),
        body.as_bytes(),
    )
    .expect("update status");
    let listed_after = cli(&socket, &["get", "links"]);
    let single = cli(&socket, &["get", "link", "muak-dummy0"]);
    let described = cli(&socket, &["describe", "link", "muak-dummy0"]);
    let deleted = cli(&socket, &["delete", "link", "muak-dummy0"]);
    let empty = cli(&socket, &["get", "links"]);
    let missing = cli(&socket, &["get", "link", "muak-dummy0"]);

    // ASSERT
    assert!(applied.status.success(), "stderr: {}", stderr(&applied));
    assert!(stdout(&applied).contains("created Link/muak-dummy0"));
    assert!(listed.status.success(), "stderr: {}", stderr(&listed));
    let list_output = stdout(&listed);
    assert!(list_output.contains("muak-dummy0"));
    assert!(list_output.contains("READY"));
    assert!(list_output.contains("ADMIN"));
    assert!(
        listed_after.status.success(),
        "stderr: {}",
        stderr(&listed_after)
    );
    let updated_output = stdout(&listed_after);
    let header = updated_output.lines().next().unwrap_or_default();
    assert!(header.contains("READY"), "{header}");
    assert!(header.contains("ADMIN"), "{header}");
    let row = updated_output
        .lines()
        .find(|line| line.contains("muak-dummy0"))
        .expect("row for muak-dummy0");
    let cells = row.split_whitespace().collect::<Vec<_>>();
    assert_eq!(cells, ["muak-dummy0", "true", "true"]);
    assert!(single.status.success(), "stderr: {}", stderr(&single));
    assert!(stdout(&single).contains("true"));
    assert!(described.status.success(), "stderr: {}", stderr(&described));
    let description = stdout(&described);
    for label in ["NAME", "KIND", "UID", "GENERATION"] {
        assert!(description.contains(label), "missing {label}");
    }
    for heading in ["Spec", "Status", "Conditions"] {
        assert!(description.contains(heading), "missing {heading}");
    }
    for column in [
        "TYPE",
        "STATUS",
        "REASON",
        "MESSAGE",
        "OBSERVED_GENERATION",
        "LAST_TRANSITION_TIME",
    ] {
        assert!(description.contains(column), "missing {column}");
    }
    assert!(description.contains("Ready"));
    assert!(description.contains("True"));
    assert!(description.contains("link is ready"));
    assert!(!description.contains("Journal"));
    assert!(deleted.status.success(), "stderr: {}", stderr(&deleted));
    assert!(stdout(&deleted).contains("deleted Link/muak-dummy0"));
    assert!(empty.status.success(), "stderr: {}", stderr(&empty));
    assert!(stdout(&empty).contains("No links found"));
    assert!(!missing.status.success());
    assert!(stderr(&missing).contains("NotFound"));
    handle.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn apply_invalid_link_reports_validation_error() {
    // ARRANGE
    let (dir, socket, handle) = start_daemon(None);
    let input = dir.path().join("input.toml");
    std::fs::write(
        &input,
        "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"muak-dummy0\"\ntype = \"dummy\"\nmtu = 100\n",
    )
    .unwrap();

    // ACT
    let applied = cli(&socket, &["apply", "-f", input.to_str().unwrap()]);
    let listed = cli(&socket, &["get", "links"]);

    // ASSERT
    assert!(!applied.status.success());
    let error = stderr(&applied);
    assert!(error.contains("Invalid"));
    assert!(error.contains("OutOfRange"));
    assert!(listed.status.success(), "stderr: {}", stderr(&listed));
    assert!(stdout(&listed).contains("No links found"));
    handle.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watch_streams_apply_and_status_update() {
    // ARRANGE
    let dir = TempDir::new().unwrap();
    let resources_path = dir.path().join("resources.toml");
    let socket = dir.path().join("run/reconciled.sock");
    let api = Arc::new(build_api(&resources_path, monotonic_now).unwrap());
    prepare_socket(&socket).unwrap();
    let server = Server::bind(&socket, Arc::clone(&api)).unwrap();
    let handle = tokio::spawn(server.serve());
    let input = dir.path().join("input.toml");
    std::fs::write(&input, LINK_TOML).unwrap();

    // ACT
    let applied = cli(&socket, &["apply", "-f", input.to_str().unwrap()]);
    let (guard, receiver, reader) = spawn_watch(&socket);
    let added = next_event(&receiver);
    let body = ready_status_body();
    api.update_status(
        "muak.dev/v1",
        "links",
        "muak-dummy0",
        Precondition::default(),
        body.as_bytes(),
    )
    .expect("update status");
    let modified = next_event(&receiver);
    drop(guard);
    reader.join().unwrap();

    // ASSERT
    assert!(applied.status.success(), "stderr: {}", stderr(&applied));
    assert_eq!(added.get("type"), Some(&json!("added")));
    assert_eq!(
        added
            .get("resource")
            .and_then(|resource| resource.get("name")),
        Some(&json!("muak-dummy0"))
    );
    assert_eq!(modified.get("type"), Some(&json!("modified")));
    let status = modified
        .get("resource")
        .and_then(|resource| resource.get("status"));
    assert_eq!(
        status.and_then(|status| status.get("ready")),
        Some(&json!(true))
    );
    assert_eq!(
        status
            .and_then(|status| status.get("conditions"))
            .and_then(Value::as_array)
            .and_then(|conditions| conditions.first())
            .and_then(|condition| condition.get("type")),
        Some(&json!("Ready"))
    );
    handle.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_links_follows_continue_pagination() {
    // ARRANGE
    let mut source = String::from("api_version = \"muak.dev/v1\"\n");
    for index in 0_u16..=100_u16 {
        write!(
            source,
            "\n[[link]]\nname = \"link{index:03}\"\ntype = \"dummy\"\n"
        )
        .unwrap();
    }
    let (_dir, socket, handle) = start_daemon(Some(&source));

    // ACT
    let listed = cli(&socket, &["get", "links"]);

    // ASSERT
    assert!(listed.status.success(), "stderr: {}", stderr(&listed));
    let output = stdout(&listed);
    assert!(output.contains("link000"));
    assert!(output.contains("link100"));
    handle.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn socket_env_override_is_used_without_the_socket_flag() {
    // ARRANGE
    let (_dir, socket, handle) = start_daemon(Some(LINK_TOML));

    // ACT
    let listed = cli_with_socket_env(&socket, &["get", "links"]);

    // ASSERT
    assert!(listed.status.success(), "stderr: {}", stderr(&listed));
    assert!(stdout(&listed).contains("muak-dummy0"));
    handle.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unknown_resource_returns_error() {
    // ARRANGE
    let (_dir, socket, handle) = start_daemon(None);

    // ACT
    let output = cli(&socket, &["get", "widgets"]);

    // ASSERT
    assert!(!output.status.success());
    let error = stderr(&output);
    assert!(error.contains("unknown resource"));
    assert!(error.contains("widgets"));
    handle.abort();
}
