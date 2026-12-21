//! Shared service status and report model.

use core::fmt;

use crate::Health;

/// Lifecycle state of a supervised service.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Accepted but not yet started.
    Pending,
    /// Spawned and initializing.
    Starting,
    /// Running and accepting work.
    Ready,
    /// Running with reduced capability.
    Degraded,
    /// Shutting down.
    Stopping,
    /// Exited or failed to become ready.
    Failed,
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let wire = match *self {
            Self::Pending => "pending",
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::Degraded => "degraded",
            Self::Stopping => "stopping",
            Self::Failed => "failed",
        };
        f.write_str(wire)
    }
}

/// Live read model of a single supervised service.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// Name of the service.
    pub name: String,
    /// Current lifecycle state.
    pub status: Status,
    /// Number of restarts observed so far.
    pub restarts: u32,
    /// Process identifier while the service runs.
    pub pid: Option<i32>,
    /// Last health reported by the service, when it reports one.
    pub health: Option<Health>,
    /// Last status message reported by the service, when it reports one.
    pub last_message: Option<String>,
}

/// Ordered read model of every supervised service.
pub type Snapshot = Vec<State>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_maps_every_variant() {
        // ARRANGE
        let cases = [
            (Status::Pending, "pending"),
            (Status::Starting, "starting"),
            (Status::Ready, "ready"),
            (Status::Degraded, "degraded"),
            (Status::Stopping, "stopping"),
            (Status::Failed, "failed"),
        ];

        // ACT
        let rendered: Vec<String> = cases.iter().map(|pair| pair.0.to_string()).collect();

        // ASSERT
        let expected: Vec<String> = cases.iter().map(|pair| pair.1.to_owned()).collect();
        assert_eq!(rendered, expected);
    }
}
