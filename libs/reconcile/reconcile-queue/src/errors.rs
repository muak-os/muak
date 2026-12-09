//! Errors returned by queue operations.

use core::fmt;

/// Reason a queue operation was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueError {
    /// The queue already holds its configured maximum of dirty keys.
    Overflow,
    /// The queue has been shut down.
    Shutdown,
    /// The key exceeded the configured retry bound.
    MaxRetries,
}

impl fmt::Display for QueueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match *self {
            Self::Overflow => "work queue is full",
            Self::Shutdown => "work queue is shut down",
            Self::MaxRetries => "work queue retry bound exceeded",
        };
        f.write_str(message)
    }
}

impl core::error::Error for QueueError {}
