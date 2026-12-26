//! Owned read models and asynchronous source port consumed by the gRPC transport.

use core::future::Future;

use tokio::sync::broadcast;

/// Owned log entry exposed by the gRPC transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Capture time in nanoseconds since the Unix epoch.
    pub timestamp_nanos: u64,
    /// Name of the service that produced the line.
    pub service: String,
    /// Stream the line was read from.
    pub stream: granola_api::log::Stream,
    /// Severity assigned to the line.
    pub level: granola_api::log::Level,
    /// Captured line content.
    pub message: String,
}

/// Owned read model of a single supervised service.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// Name of the service.
    pub name: String,
    /// Current lifecycle state.
    pub status: granola_api::service::Status,
    /// Number of restarts observed so far.
    pub restarts: u32,
    /// Process identifier while the service runs.
    pub pid: Option<i32>,
    /// Last health reported by the service, when it reports one.
    pub health: Option<granola_api::Health>,
    /// Last status message reported by the service, when it reports one.
    pub last_message: Option<String>,
}

/// Ordered read model of every supervised service.
pub type Snapshot = Vec<State>;

/// Asynchronous source of owned log entries consumed by the gRPC transport.
pub trait Source {
    /// Queries stored entries, optionally filtered to one service and limited to
    /// the most recent `tail` entries when non-zero.
    fn query(
        &self,
        service: Option<String>,
        tail: usize,
    ) -> impl Future<Output = Vec<Entry>> + Send;

    /// Subscribes to live entries, or returns `None` when unsupported.
    fn subscribe(&self) -> impl Future<Output = Option<broadcast::Receiver<Entry>>> + Send;
}
