//! Log entry and stream/level model types.

use serde::{Deserialize, Serialize};

/// Output stream a log line was captured from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stream {
    /// Standard output stream.
    Stdout,
    /// Standard error stream.
    Stderr,
}

/// Severity level for a log entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Failure that prevents further operation.
    Error,
    /// Recoverable problem worth surfacing.
    Warn,
    /// Normal operational message.
    Info,
    /// Diagnostic detail for development.
    Debug,
}

impl TryFrom<u8> for Level {
    type Error = u8;

    fn try_from(number: u8) -> Result<Self, u8> {
        match number {
            0..=3 => Ok(Self::Error),
            4 => Ok(Self::Warn),
            5 | 6 => Ok(Self::Info),
            7 => Ok(Self::Debug),
            other => Err(other),
        }
    }
}

/// A single captured log line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Capture timestamp preserving the legacy nanosecond value.
    pub timestamp: u64,
    /// Name of the service that produced the line.
    pub service: String,
    /// Stream the line was read from.
    pub stream: Stream,
    /// Captured line content.
    pub message: String,
    /// Severity assigned to the line.
    pub level: Level,
}

/// Ordered list of log entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entries {
    /// Log entries in server-defined order.
    pub entries: Vec<Entry>,
}
