//! `logs` command implementation over the HTTP/2 JSON API.

use core::time::Duration;
use std::io::Result as IoResult;

use anyhow::{Error as AnyhowError, Result};
use api::error::ApiError;
use api::log::{Entries, Entry, Level};
use api::route::Method;
use api_http::client::Client;
use percent_encoding::NON_ALPHANUMERIC;
use tui::console::Console;
use tui::style::Role;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const FOLLOW_TIMEOUT: Duration = Duration::from_hours(24);

/// Parses a log level name.
pub(crate) fn parse_level(level: &str) -> Result<Level, String> {
    match level.to_lowercase().as_str() {
        "error" => Ok(Level::Error),
        "warn" => Ok(Level::Warn),
        "info" => Ok(Level::Info),
        "debug" => Ok(Level::Debug),
        _ => Err(format!(
            "invalid level '{level}' (expected: error, warn, info, debug)"
        )),
    }
}

/// Fetches and displays service logs.
pub(crate) async fn handle(
    client: &mut Client,
    service: Option<String>,
    tail: Option<u32>,
    follow: bool,
    level: Option<Level>,
    console: &Console,
) -> Result<()> {
    if follow {
        handle_follow(client, service, level, console).await
    } else {
        handle_get(client, service, tail.unwrap_or(0), level, console).await
    }
}

// Fetches a batch of recent logs.
async fn handle_get(
    client: &mut Client,
    service: Option<String>,
    tail: u32,
    level: Option<Level>,
    console: &Console,
) -> Result<()> {
    let path = path_for(service.as_deref(), tail);
    let request = api_http::client::empty_request(Method::Get, &path)?;
    let entries: Entries = client.call(request, REQUEST_TIMEOUT).await?;

    for entry in &entries.entries {
        if should_display(entry, level) {
            print_entry(console, entry)?;
        }
    }

    Ok(())
}

// Follows live log output until the stream ends or the follow timeout expires.
async fn handle_follow(
    client: &mut Client,
    service: Option<String>,
    level: Option<Level>,
    console: &Console,
) -> Result<()> {
    let path = follow_path(service.as_deref());

    follow_with_timeout(client, &path, level, console, FOLLOW_TIMEOUT).await
}

async fn follow_with_timeout(
    client: &mut Client,
    path: &str,
    level: Option<Level>,
    console: &Console,
    follow_timeout: Duration,
) -> Result<()> {
    match tokio::time::timeout(follow_timeout, consume_follow(client, path, level, console)).await {
        Ok(result) => result,
        Err(_elapsed) => Err(AnyhowError::new(ApiError::timeout("log follow timed out"))),
    }
}

async fn consume_follow(
    client: &mut Client,
    path: &str,
    level: Option<Level>,
    console: &Console,
) -> Result<()> {
    let request = api_http::client::empty_request(Method::Get, path)?;
    let response = client.send(request).await?;
    let mut lines = api_http::ndjson::expect(response).await?;

    while let Some(entry) = lines.next::<Entry>().await? {
        if should_display(&entry, level) {
            print_entry(console, &entry)?;
        }
    }

    Ok(())
}

fn path_for(service: Option<&str>, tail: u32) -> String {
    let mut pairs = Vec::new();
    if let Some(service) = service {
        pairs.push(format!(
            "service={}",
            percent_encoding::utf8_percent_encode(service, NON_ALPHANUMERIC)
        ));
    }
    if tail != 0 {
        pairs.push(format!("tail={tail}"));
    }

    if pairs.is_empty() {
        "/v1/logs".to_owned()
    } else {
        format!("/v1/logs?{}", pairs.join("&"))
    }
}

fn follow_path(service: Option<&str>) -> String {
    match service {
        Some(service) => format!(
            "/v1/logs/follow?service={}",
            percent_encoding::utf8_percent_encode(service, NON_ALPHANUMERIC)
        ),
        None => "/v1/logs/follow".to_owned(),
    }
}

// Returns true if the entry's level is at or below the threshold.
fn should_display(entry: &Entry, max_level: Option<Level>) -> bool {
    match max_level {
        Some(threshold) => entry.level <= threshold,
        None => entry.level <= Level::Info,
    }
}

// Formats and prints a single log entry with level-based coloring.
fn print_entry(console: &Console, entry: &Entry) -> IoResult<()> {
    let line = format!("[{}] {}", entry.service, entry.message);

    match entry.level {
        Level::Error => console.line(Role::ErrorText, &line),
        Level::Warn => console.line(Role::Warn, &line),
        Level::Debug => console.line(Role::Muted, &line),
        Level::Info => console.line(Role::Info, &line),
    }
}

#[cfg(test)]
mod tests {
    use core::future::{Pending, Ready};
    use core::time::Duration;

    use api::error::Code;
    use api::log::Stream;
    use api_http::body::Body;
    use hyper::body::{Bytes, Incoming};
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tokio::sync::mpsc;
    use tui::output::Flags;

    use super::*;

    fn get_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let uri = parts.uri;
        if uri.path() != "/v1/logs" || uri.query() != Some("service=kernel&tail=2") {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request URI")));
        }
        let entries = vec![
            Entry {
                timestamp: 1,
                service: "kernel".to_owned(),
                stream: Stream::Stdout,
                message: "first".to_owned(),
                level: Level::Debug,
            },
            Entry {
                timestamp: 2,
                service: "kernel".to_owned(),
                stream: Stream::Stderr,
                message: "second".to_owned(),
                level: Level::Info,
            },
        ];

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Entries { entries },
        ))
    }

    fn follow_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let uri = parts.uri;
        if uri.path() != "/v1/logs/follow" || uri.query() != Some("service=kernel") {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request URI")));
        }
        let (tx, rx) = mpsc::channel(4);
        tokio::spawn(async move {
            let _first = tx
                .send(Bytes::from_static(
                    b"{\"timestamp\":1,\"service\":\"kernel\",\"stream\":\"stdout\",\"message\":\"live\",\"level\":\"info\"}\n",
                ))
                .await;
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _second = tx
                .send(Bytes::from_static(
                    b"{\"timestamp\":2,\"service\":\"kernel\",\"stream\":\"stdout\",\"message\":\"live2\",\"level\":\"warn\"}\n",
                ))
                .await;
        });

        core::future::ready(Ok(api_http::ndjson::response(rx)))
    }

    fn stalled_handler(_request: Request<Incoming>) -> Pending<Result<Response<Body>, ApiError>> {
        core::future::pending()
    }

    #[test]
    fn parse_level_accepts_all_valid_names() {
        // ARRANGE & ACT & ASSERT
        assert_eq!(parse_level("error").unwrap(), Level::Error);
        assert_eq!(parse_level("warn").unwrap(), Level::Warn);
        assert_eq!(parse_level("info").unwrap(), Level::Info);
        assert_eq!(parse_level("debug").unwrap(), Level::Debug);
    }

    #[test]
    fn parse_level_is_case_insensitive() {
        // ARRANGE & ACT & ASSERT
        assert_eq!(parse_level("DEBUG").unwrap(), Level::Debug);
        assert_eq!(parse_level("Error").unwrap(), Level::Error);
    }

    #[test]
    fn parse_level_rejects_invalid_name() {
        // ARRANGE & ACT
        let result = parse_level("trace");

        // ASSERT
        result.unwrap_err();
    }

    fn make_entry(level: Level) -> Entry {
        Entry {
            timestamp: 0,
            service: "svc".to_owned(),
            stream: Stream::Stdout,
            message: "msg".to_owned(),
            level,
        }
    }

    #[test]
    fn should_display_defaults_to_info_threshold() {
        // ARRANGE
        let error = make_entry(Level::Error);
        let warn = make_entry(Level::Warn);
        let info = make_entry(Level::Info);
        let debug = make_entry(Level::Debug);

        // ACT & ASSERT
        assert!(should_display(&error, None));
        assert!(should_display(&warn, None));
        assert!(should_display(&info, None));
        assert!(!should_display(&debug, None));
    }

    #[test]
    fn should_display_with_debug_threshold_shows_all() {
        // ARRANGE
        let threshold = Some(Level::Debug);

        // ACT & ASSERT
        assert!(should_display(&make_entry(Level::Error), threshold));
        assert!(should_display(&make_entry(Level::Warn), threshold));
        assert!(should_display(&make_entry(Level::Info), threshold));
        assert!(should_display(&make_entry(Level::Debug), threshold));
    }

    #[test]
    fn should_display_with_error_threshold_shows_only_errors() {
        // ARRANGE
        let threshold = Some(Level::Error);

        // ACT & ASSERT
        assert!(should_display(&make_entry(Level::Error), threshold));
        assert!(!should_display(&make_entry(Level::Warn), threshold));
        assert!(!should_display(&make_entry(Level::Info), threshold));
        assert!(!should_display(&make_entry(Level::Debug), threshold));
    }

    #[test]
    fn should_display_with_warn_threshold_shows_error_and_warn() {
        // ARRANGE
        let threshold = Some(Level::Warn);

        // ACT & ASSERT
        assert!(should_display(&make_entry(Level::Error), threshold));
        assert!(should_display(&make_entry(Level::Warn), threshold));
        assert!(!should_display(&make_entry(Level::Info), threshold));
        assert!(!should_display(&make_entry(Level::Debug), threshold));
    }

    #[test]
    fn path_for_encodes_service_and_omits_zero_tail() {
        // ARRANGE & ACT
        let encoded = path_for(Some("api gateway"), 0);
        let all = path_for(None, 0);
        let tailed = path_for(Some("kernel"), 5);
        let follow = follow_path(Some("api gateway"));

        // ASSERT
        assert_eq!(encoded, "/v1/logs?service=api%20gateway");
        assert_eq!(all, "/v1/logs");
        assert_eq!(tailed, "/v1/logs?service=kernel&tail=5");
        assert_eq!(follow, "/v1/logs/follow?service=api%20gateway");
    }

    #[test]
    fn production_logs_and_dmesg_follow_timeouts_match_contract() {
        // ARRANGE & ACT
        let request = REQUEST_TIMEOUT;
        let follow = FOLLOW_TIMEOUT;

        // ASSERT
        assert_eq!(request, Duration::from_secs(30));
        assert_eq!(follow, Duration::from_hours(24));
        assert_eq!(follow.as_secs(), 86_400);
    }

    #[tokio::test]
    async fn http_get_sends_strict_query_and_succeeds() {
        // ARRANGE
        let server = MockHttpServer::start(get_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(
            &mut client,
            Some("kernel".to_owned()),
            Some(2),
            false,
            Some(Level::Debug),
            &console,
        )
        .await;

        // ASSERT
        result.expect("logs get should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn http_follow_streams_ndjson_until_close() {
        // ARRANGE
        let server = MockHttpServer::start(follow_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(
            &mut client,
            Some("kernel".to_owned()),
            None,
            true,
            None,
            &console,
        )
        .await;

        // ASSERT
        result.expect("logs follow should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn follow_timeout_maps_to_api_timeout() {
        // ARRANGE
        let server = MockHttpServer::start(stalled_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let error = follow_with_timeout(
            &mut client,
            "/v1/logs/follow",
            None,
            &console,
            Duration::from_millis(20),
        )
        .await
        .expect_err("stalled follow must time out");
        drop(server);

        // ASSERT
        let api_error = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<ApiError>())
            .expect("context-wrapped API error");
        assert_eq!(api_error.code(), Code::Timeout);
    }
}
