//! Typed watch event streaming over an open line stream.

use reconcile_api_unix::client::LineStream;
use reconcile_client::wire::events::WatchEvent;
use serde_json::Value;

use crate::error::ClientError;

/// Typed NDJSON watch stream over an open line stream.
pub struct WatchStream {
    lines: LineStream,
}

impl WatchStream {
    /// Reads and parses the next non-empty watch event, returning `None` at end of stream.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Io`] on stream transport failures, [`ClientError::Json`] when a
    /// line is not valid JSON, and [`ClientError::Decode`] when the event shape is invalid.
    pub async fn next_event(&mut self) -> Result<Option<WatchEvent>, ClientError> {
        let Some(line) = self.next_non_empty_line().await? else {
            return Ok(None);
        };
        let value = serde_json::from_str::<Value>(&line)?;
        let event = WatchEvent::parse(value)?;

        Ok(Some(event))
    }

    /// Wraps an open line stream with typed watch event parsing.
    #[must_use = "creates a typed watch stream"]
    pub(crate) const fn new(lines: LineStream) -> Self {
        Self { lines }
    }

    async fn next_non_empty_line(&mut self) -> Result<Option<String>, ClientError> {
        let mut line = self.lines.next_line().await?;
        while line.as_deref().is_some_and(|text| text.trim().is_empty()) {
            line = self.lines.next_line().await?;
        }

        Ok(line)
    }
}
