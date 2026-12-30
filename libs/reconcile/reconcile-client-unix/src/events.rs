//! Typed watch event streaming over an open line stream.

use reconcile_client::wire::events::WatchEvent;
use reconcile_client::{WatchLines, ops};

use crate::error::ClientError;
use crate::raw::LineStream;

/// Typed NDJSON watch stream over an open line stream.
pub struct WatchStream {
    lines: LineStream,
}

impl WatchStream {
    /// Reads and parses the next non-empty watch event, returning `None` at end of stream.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on stream transport failures, invalid JSON lines, or invalid event
    /// shapes.
    pub async fn next_event(&mut self) -> Result<Option<WatchEvent>, ClientError> {
        ops::next_watch_event(self).await.map_err(ClientError::from)
    }

    /// Wraps an open line stream with typed watch event parsing.
    #[must_use = "creates a typed watch stream"]
    pub(crate) const fn new(lines: LineStream) -> Self {
        Self { lines }
    }
}

impl WatchLines for WatchStream {
    type Error = ClientError;

    async fn next_line(&mut self) -> Result<Option<String>, Self::Error> {
        self.lines.next_line().await.map_err(ClientError::Io)
    }
}
