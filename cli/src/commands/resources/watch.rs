//! `watch` command: stream resource events from the socket.

use std::path::Path;

use anyhow::Result;
use reconcile_api::remote::WatchEvents;
use reconcile_api::wire::WatchEventJson;
use tui::console::Console;

use super::{OutputFormat, connect, lookup};

/// Handles the `watch` command: streams events until the connection closes.
///
/// # Errors
///
/// Returns an error when the resource kind is unknown, the socket cannot be
/// reached, the API rejects the watch, or an event cannot be rendered.
pub(crate) async fn handle(
    socket: &Path,
    resource: &str,
    output: OutputFormat,
    console: &Console,
) -> Result<()> {
    let definition = lookup(resource)?;
    let client = connect(socket).await?;
    let mut events = client.watch(definition.plural, 0).await?;

    if output == OutputFormat::Table {
        console.write(&format!("{:<8}  NAME  VERSION\n", "EVENT"))?;
    }

    while let Some(event) = next(&mut events).await? {
        console.write(&format_event(&event, output)?)?;
    }

    Ok(())
}

/// Reads the next event, or `None` once the stream closes.
///
/// # Errors
///
/// Returns an error when the stream reports a transport or API failure.
pub async fn next(events: &mut WatchEvents) -> Result<Option<WatchEventJson>> {
    match events.next().await {
        Some(Ok(event)) => Ok(Some(event)),
        Some(Err(error)) => Err(error.into()),
        None => Ok(None),
    }
}

/// Formats one event as a table line or a JSON line.
///
/// # Errors
///
/// Returns an error when the event cannot be serialized as JSON.
pub fn format_event(event: &WatchEventJson, output: OutputFormat) -> Result<String> {
    match output {
        OutputFormat::Table => Ok(line(event)),
        OutputFormat::Json => Ok(format!("{}\n", serde_json::to_string(event)?)),
    }
}

fn line(event: &WatchEventJson) -> String {
    match *event {
        WatchEventJson::Added { ref resource } => event_line(
            "ADDED",
            &resource.name,
            &resource.resource_version.to_string(),
        ),
        WatchEventJson::Modified { ref new, .. } => {
            event_line("MODIFIED", &new.name, &new.resource_version.to_string())
        }
        WatchEventJson::Deleted { ref resource } => event_line(
            "DELETED",
            &resource.name,
            &resource.resource_version.to_string(),
        ),
        WatchEventJson::Bookmark { version } => event_line("BOOKMARK", "-", &version.to_string()),
        WatchEventJson::Resync => event_line("RESYNC", "-", "-"),
    }
}

fn event_line(kind: &str, name: &str, version: &str) -> String {
    format!("{kind:<8}  {name}  {version}\n")
}
