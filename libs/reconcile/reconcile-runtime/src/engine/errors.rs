//! Failures returned by the controller runtime and driver.

use core::fmt;

use reconcile_core::key::Kind;
use reconcile_queue::errors::QueueError;
use reconcile_store::errors::StoreError;

/// Failure returned by sync, tick, run or shutdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverError {
    /// A queue rejected an operation.
    Queue {
        /// Controller that owns the queue.
        controller: &'static str,
        /// Error the queue returned.
        error: QueueError,
    },
    /// The shutdown deadline passed before the queues drained.
    ShutdownTimeout,
    /// A store operation failed.
    Store {
        /// Error the store returned.
        error: StoreError,
    },
    /// A watch stream disconnected before it synced.
    SyncFailed {
        /// Controller that failed to sync.
        controller: &'static str,
        /// Kind whose watch disconnected.
        kind: Kind,
    },
    /// A watch stream did not sync within the controller timeout.
    SyncTimeout {
        /// Controller that timed out.
        controller: &'static str,
        /// Kind whose watch timed out.
        kind: Kind,
    },
}

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Queue { controller, error } => write!(f, "{controller}: {error}"),
            Self::ShutdownTimeout => f.write_str("shutdown deadline exceeded"),
            Self::Store { error } => error.fmt(f),
            Self::SyncFailed { controller, kind } => {
                write!(f, "{controller} failed to sync {kind}")
            }
            Self::SyncTimeout { controller, kind } => {
                write!(f, "{controller} timed out syncing {kind}")
            }
        }
    }
}

impl core::error::Error for DriverError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match *self {
            Self::Queue { ref error, .. } => Some(error),
            Self::Store { ref error } => Some(error),
            Self::ShutdownTimeout | Self::SyncFailed { .. } | Self::SyncTimeout { .. } => None,
        }
    }
}
