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
///
/// # Errors
///
/// Returns an error when the log request fails or output cannot be written.
pub async fn handle(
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

/// Follows a log stream until it closes or the timeout expires.
///
/// # Errors
///
/// Returns an error when the stream cannot be consumed, the timeout expires,
/// or output cannot be written.
pub async fn follow_with_timeout(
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
    use core::time::Duration;

    use api::log::Stream;

    use super::*;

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
}
