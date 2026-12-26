//! Shared service status and report model.

use core::fmt;

use crate::Health;

/// Lifecycle state of a supervised service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

impl Status {
    /// Returns the wire representation of this status value.
    #[must_use = "callers need the wire string to report status"]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::Degraded => "degraded",
            Self::Stopping => "stopping",
            Self::Failed => "failed",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Live read model of a single supervised service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State<'a> {
    /// Name of the service.
    pub name: &'a str,
    /// Current lifecycle state.
    pub status: Status,
    /// Number of restarts observed so far.
    pub restarts: u32,
    /// Process identifier while the service runs.
    pub pid: Option<i32>,
    /// Last health reported by the service, when it reports one.
    pub health: Option<Health>,
    /// Last status message reported by the service, when it reports one.
    pub last_message: Option<&'a str>,
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::string::ToString as _;

    use super::*;

    #[test]
    fn as_str_maps_every_variant() {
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
        let rendered: [&str; 6] = cases.map(|pair| pair.0.as_str());

        // ASSERT
        assert_eq!(rendered, cases.map(|pair| pair.1));
    }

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

        // ACT & ASSERT
        for (status, expected) in cases {
            assert_eq!(status.to_string(), expected);
        }
    }

    #[test]
    fn state_borrows_name_and_last_message() {
        // ARRANGE
        let name = "myservice";
        let last_message = "running";

        // ACT
        let state = State {
            name,
            status: Status::Ready,
            restarts: 2,
            pid: Some(42_i32),
            health: Some(Health::Healthy),
            last_message: Some(last_message),
        };
        let copied = state;

        // ASSERT
        assert_eq!(copied.name, name);
        assert_eq!(copied.status, Status::Ready);
        assert_eq!(copied.restarts, 2);
        assert_eq!(copied.pid, Some(42_i32));
        assert_eq!(copied.health, Some(Health::Healthy));
        assert_eq!(copied.last_message, Some(last_message));
    }
}
