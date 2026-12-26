//! Input, effect, and step vocabulary of the supervisor state machine.

use granola_api::notify;

/// Input the supervisor consumes on each step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input<'a> {
    /// Start dependency-ready services and publish the initial status.
    Start,
    /// Drain pending effects without new external input.
    Poll,
    /// A monotonic timer deadline elapsed at the current time.
    Timer,
    /// The runtime spawned a service process.
    Spawned {
        /// Service name.
        name: &'a str,
        /// Process identifier assigned by the spawner.
        pid: i32,
    },
    /// The runtime failed to spawn a service.
    SpawnFailed {
        /// Service name.
        name: &'a str,
        /// Human readable spawn error.
        error: &'a str,
    },
    /// The reaper observed a supervised process exit.
    Exited {
        /// Service name.
        name: &'a str,
        /// Process identifier reported by the reaper.
        pid: i32,
        /// Exit code when the process exited normally.
        exit_code: Option<i32>,
        /// Terminating signal when the process was killed.
        signal: Option<i32>,
    },
    /// A decoded notify message arrived with kernel credentials.
    Notification {
        /// Sender process identifier from kernel credentials.
        sender: i32,
        /// Decoded notify message.
        message: notify::Message<'a>,
    },
}

/// Effect the supervisor requests from the runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect<'a> {
    /// Spawn the named service with its command line.
    Spawn {
        /// Service name.
        name: &'a str,
        /// Configured command line.
        command: &'a str,
    },
    /// Release the cgroup of a service that exited.
    ReleaseCgroup {
        /// Service name.
        name: &'a str,
    },
    /// Publish the current status rows.
    PublishStatus,
}

/// Outcome of one supervisor step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step<'a> {
    /// The supervisor produced an effect for the runtime.
    Effect(Effect<'a>),
    /// The supervisor is waiting for input or for its wake deadline.
    Wait,
}
