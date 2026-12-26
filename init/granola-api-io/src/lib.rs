//! Owned granola read models and asynchronous log source port.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use core::future::Future;

use tokio::sync::broadcast;

/// Owned log entry exposed to transport adapters.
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

/// Asynchronous source of owned log entries consumed by transport adapters.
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

impl Entry {
    /// Creates an owned entry from a borrowed API log entry.
    #[must_use = "callers need the owned entry across transport boundaries"]
    pub fn from_api(entry: granola_api::log::Entry<'_>) -> Self {
        Self {
            timestamp_nanos: entry.timestamp_nanos,
            service: entry.service.to_owned(),
            stream: entry.stream,
            level: entry.level,
            message: entry.message.to_owned(),
        }
    }

    /// Borrows this entry as an API log entry.
    #[must_use = "callers need the borrowed view to encode log entries"]
    pub fn as_api(&self) -> granola_api::log::Entry<'_> {
        granola_api::log::Entry {
            timestamp_nanos: self.timestamp_nanos,
            service: &self.service,
            stream: self.stream,
            level: self.level,
            message: &self.message,
        }
    }
}

impl State {
    /// Creates an owned state from a borrowed API service state.
    #[must_use = "callers need the owned state across transport boundaries"]
    pub fn from_api(state: granola_api::service::State<'_>) -> Self {
        Self {
            name: state.name.to_owned(),
            status: state.status,
            restarts: state.restarts,
            pid: state.pid,
            health: state.health,
            last_message: state.last_message.map(str::to_owned),
        }
    }

    /// Borrows this state as an API service state.
    #[must_use = "callers need the borrowed view to encode service states"]
    pub fn as_api(&self) -> granola_api::service::State<'_> {
        granola_api::service::State {
            name: &self.name,
            status: self.status,
            restarts: self.restarts,
            pid: self.pid,
            health: self.health,
            last_message: self.last_message.as_deref(),
        }
    }
}

#[cfg(test)]
mod tests {
    use granola_api::Health;
    use granola_api::log::{Entry as ApiEntry, Level, Stream};
    use granola_api::service::{State as ApiState, Status};

    use super::*;

    #[test]
    fn entry_roundtrips_through_api_view() {
        // ARRANGE
        let entry = Entry {
            timestamp_nanos: 1234,
            service: "myservice".to_owned(),
            stream: Stream::Stderr,
            level: Level::Warn,
            message: "hello".to_owned(),
        };

        // ACT
        let view = entry.as_api();
        let roundtripped = Entry::from_api(view);

        // ASSERT
        assert_eq!(roundtripped, entry);
        assert_eq!(
            view,
            ApiEntry {
                timestamp_nanos: 1234,
                service: "myservice",
                stream: Stream::Stderr,
                level: Level::Warn,
                message: "hello",
            }
        );
    }

    #[test]
    fn entry_from_api_owns_borrowed_strings() {
        // ARRANGE
        let service = String::from("myservice");
        let message = String::from("line");
        let view = ApiEntry {
            timestamp_nanos: 9,
            service: &service,
            stream: Stream::Stdout,
            level: Level::Info,
            message: &message,
        };

        // ACT
        let entry = Entry::from_api(view);
        drop(service);
        drop(message);

        // ASSERT
        assert_eq!(entry.service, "myservice");
        assert_eq!(entry.message, "line");
    }

    #[test]
    fn state_roundtrips_through_api_view() {
        // ARRANGE
        let state = State {
            name: "alpha".to_owned(),
            status: Status::Ready,
            restarts: 2,
            pid: Some(42_i32),
            health: Some(Health::Degraded),
            last_message: Some("syncing".to_owned()),
        };

        // ACT
        let view = state.as_api();
        let roundtripped = State::from_api(view);

        // ASSERT
        assert_eq!(roundtripped, state);
        assert_eq!(view.name, "alpha");
        assert_eq!(view.last_message, Some("syncing"));
    }

    #[test]
    fn state_from_api_owns_borrowed_strings() {
        // ARRANGE
        let name = String::from("alpha");
        let last_message = String::from("ready");
        let view = ApiState {
            name: &name,
            status: Status::Ready,
            restarts: 1,
            pid: Some(7_i32),
            health: Some(Health::Healthy),
            last_message: Some(&last_message),
        };

        // ACT
        let state = State::from_api(view);
        drop(name);
        drop(last_message);

        // ASSERT
        assert_eq!(state.name, "alpha");
        assert_eq!(state.last_message.as_deref(), Some("ready"));
    }

    #[test]
    fn state_preserves_present_empty_last_message() {
        // ARRANGE
        let present = State {
            name: "alpha".to_owned(),
            status: Status::Ready,
            restarts: 0,
            pid: None,
            health: Some(Health::Healthy),
            last_message: Some(String::new()),
        };
        let absent = State {
            name: "beta".to_owned(),
            status: Status::Ready,
            restarts: 0,
            pid: None,
            health: Some(Health::Healthy),
            last_message: None,
        };

        // ACT
        let present_view = present.as_api();
        let present_roundtripped = State::from_api(present_view);
        let absent_view = absent.as_api();
        let absent_roundtripped = State::from_api(absent_view);

        // ASSERT
        assert_eq!(present_view.last_message, Some(""));
        assert_eq!(present_roundtripped.last_message.as_deref(), Some(""));
        assert_eq!(absent_view.last_message, None);
        assert_eq!(absent_roundtripped.last_message, None);
    }
}
