//! Service status and health model types.

use core::fmt;
use core::str::FromStr;

use serde::{Deserialize, Serialize};

/// Health status reported by a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    /// Every component reports normal operation.
    Healthy,
    /// Service runs with reduced capability.
    Degraded,
    /// Service cannot perform its function.
    Unhealthy,
}

impl Health {
    /// Returns the wire representation of this health value.
    #[must_use = "callers need the wire string to report health"]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Unhealthy => "unhealthy",
        }
    }
}

impl FromStr for Health {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "healthy" => Ok(Self::Healthy),
            "degraded" => Ok(Self::Degraded),
            "unhealthy" => Ok(Self::Unhealthy),
            _ => Err(()),
        }
    }
}

/// Lifecycle state of a supervised service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// Ordered list of supervised service states.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// Service states in supervisor order.
    pub states: Vec<State>,
}
