//! Structured observations emitted by the supervisor state machine.

use alloc::string::String;
use core::fmt;
use core::time::Duration;

use granola_api::Health;
use granola_api::log::Level;

/// A structured operator-facing event recorded by the supervisor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Observation {
    /// A supervised service process exited.
    ServiceExited {
        /// Name of the service.
        service: String,
        /// Process identifier reported by the reaper.
        pid: i32,
        /// Exit code when the process exited normally.
        exit_code: Option<i32>,
        /// Terminating signal when the process was killed.
        signal: Option<i32>,
    },
    /// A service exited cleanly and will not restart.
    ServiceExitedCleanly {
        /// Name of the service.
        service: String,
    },
    /// A service reached its permanent failure state.
    ServiceFailedPermanently {
        /// Name of the service.
        service: String,
        /// Number of restarts attempted at the time of failure.
        restarts: u32,
    },
    /// Spawning a known service failed.
    SpawnFailed {
        /// Name of the service.
        service: String,
        /// Restart attempt number, starting at one.
        attempt: u32,
        /// Maximum restart attempts allowed in the window.
        max_attempts: u32,
        /// Human readable spawn error.
        error: String,
    },
    /// Spawning an unknown service failed.
    SpawnFailedUnknown {
        /// Name requested for the unknown service.
        service: String,
        /// Human readable spawn error.
        error: String,
    },
    /// A service stays failed after the final spawn attempt.
    SpawnStaysFailed {
        /// Name of the service.
        service: String,
        /// Human readable error from the last spawn attempt.
        error: String,
    },
    /// A delayed restart was scheduled for a service.
    RetryScheduled {
        /// Name of the service.
        service: String,
        /// Restart attempt number, starting at one.
        attempt: u32,
        /// Maximum restart attempts allowed in the window.
        max_attempts: u32,
        /// Delay before the next spawn attempt.
        delay: Duration,
    },
    /// A service reported that it is ready.
    ServiceReady {
        /// Name of the service.
        service: String,
    },
    /// A service reported that it is stopping.
    ServiceStopping {
        /// Name of the service.
        service: String,
        /// Reason reported by the service.
        reason: String,
    },
    /// A notification named a service the supervisor does not track.
    UnknownNotificationService {
        /// Name from the notification.
        service: String,
    },
    /// A notification carried a sender that does not match the tracked PID.
    ForeignNotification {
        /// Name from the notification.
        service: String,
        /// Sender PID from kernel credentials.
        sender: i32,
        /// PID currently tracked by the supervisor.
        tracked_pid: Option<i32>,
    },
    /// A service reported a status text and health.
    ServiceStatus {
        /// Name of the service.
        service: String,
        /// Reported status text.
        text: String,
        /// Reported health.
        health: Health,
    },
}

impl Observation {
    /// Returns the severity at which the observation should be reported.
    #[must_use = "observability needs the level to report the observation"]
    pub const fn level(&self) -> Level {
        match *self {
            Self::ServiceExited { .. } | Self::UnknownNotificationService { .. } => Level::Warn,
            Self::ServiceExitedCleanly { .. }
            | Self::RetryScheduled { .. }
            | Self::ServiceReady { .. }
            | Self::ServiceStopping { .. } => Level::Info,
            Self::ServiceFailedPermanently { .. }
            | Self::SpawnFailed { .. }
            | Self::SpawnFailedUnknown { .. }
            | Self::SpawnStaysFailed { .. } => Level::Error,
            Self::ForeignNotification { .. } => Level::Debug,
            Self::ServiceStatus { health, .. } => match health {
                Health::Healthy => Level::Info,
                Health::Degraded => Level::Warn,
                Health::Unhealthy => Level::Error,
            },
        }
    }
}

impl fmt::Display for Observation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ServiceExited {
                ref service,
                pid,
                exit_code,
                signal,
            } => match (exit_code, signal) {
                (Some(code), _) => {
                    write!(f, "Service {service} (PID {pid}) exited with code {code}")
                }
                (_, Some(sig)) => {
                    write!(f, "Service {service} (PID {pid}) killed by signal {sig}")
                }
                _ => write!(f, "Service {service} (PID {pid}) exited"),
            },
            Self::ServiceExitedCleanly { ref service } => {
                write!(f, "Service {service} exited cleanly, will not restart")
            }
            Self::ServiceFailedPermanently {
                ref service,
                restarts,
            } => {
                write!(
                    f,
                    "Service {service} failed permanently after {restarts} restarts"
                )
            }
            Self::SpawnFailed {
                ref service,
                attempt,
                max_attempts,
                ref error,
            } => write!(
                f,
                "Failed to spawn service {service} (attempt {attempt}/{max_attempts}): {error}"
            ),
            Self::SpawnFailedUnknown {
                ref service,
                ref error,
            } => {
                write!(f, "Failed to spawn unknown service {service}: {error}")
            }
            Self::SpawnStaysFailed {
                ref service,
                ref error,
            } => {
                write!(
                    f,
                    "Service {service} stays failed, last spawn error: {error}"
                )
            }
            Self::RetryScheduled {
                ref service,
                attempt,
                max_attempts,
                delay,
            } => {
                write!(
                    f,
                    "Will restart {service} (attempt {attempt}/{max_attempts}) after "
                )?;
                write_delay(f, delay)
            }
            Self::ServiceReady { ref service } => write!(f, "Service {service} ready"),
            Self::ServiceStopping {
                ref service,
                ref reason,
            } => {
                write!(f, "Service {service} stopping: {reason}")
            }
            Self::UnknownNotificationService { ref service } => {
                write!(f, "Notification from unknown service: {service}")
            }
            Self::ForeignNotification {
                ref service,
                sender,
                tracked_pid,
            } => match tracked_pid {
                Some(pid) => write!(
                    f,
                    "Ignoring notification from PID {sender} for {service} (tracked PID Some({pid}))"
                ),
                None => write!(
                    f,
                    "Ignoring notification from PID {sender} for {service} (tracked PID None)"
                ),
            },
            Self::ServiceStatus {
                ref service,
                ref text,
                ..
            } => {
                write!(f, "Service {service} status: {text}")
            }
        }
    }
}

fn write_delay(formatter: &mut fmt::Formatter<'_>, delay: Duration) -> fmt::Result {
    if delay.subsec_nanos() == 0 {
        write!(formatter, "{}s", delay.as_secs())
    } else {
        write!(formatter, "{}ms", delay.as_millis())
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString as _;

    use super::*;

    fn text(observation: &Observation) -> (Level, String) {
        (observation.level(), observation.to_string())
    }

    #[test]
    fn display_preserves_exit_messages() {
        // ARRANGE
        let code_exit = Observation::ServiceExited {
            service: String::from("svc"),
            pid: 42_i32,
            exit_code: Some(1_i32),
            signal: None,
        };
        let signal_exit = Observation::ServiceExited {
            service: String::from("svc"),
            pid: 42_i32,
            exit_code: None,
            signal: Some(9_i32),
        };
        let plain_exit = Observation::ServiceExited {
            service: String::from("svc"),
            pid: 42_i32,
            exit_code: None,
            signal: None,
        };

        // ACT
        let rendered = [&code_exit, &signal_exit, &plain_exit].map(text);

        // ASSERT
        assert_eq!(
            rendered,
            [
                (
                    Level::Warn,
                    String::from("Service svc (PID 42) exited with code 1"),
                ),
                (
                    Level::Warn,
                    String::from("Service svc (PID 42) killed by signal 9"),
                ),
                (Level::Warn, String::from("Service svc (PID 42) exited")),
            ]
        );
    }

    #[test]
    fn display_preserves_recovery_messages() {
        // ARRANGE
        let clean = Observation::ServiceExitedCleanly {
            service: String::from("svc"),
        };
        let permanent = Observation::ServiceFailedPermanently {
            service: String::from("svc"),
            restarts: 5_u32,
        };
        let retry = Observation::RetryScheduled {
            service: String::from("svc"),
            attempt: 2_u32,
            max_attempts: 5_u32,
            delay: Duration::from_secs(1),
        };

        // ACT
        let rendered = [&clean, &permanent, &retry].map(text);

        // ASSERT
        assert_eq!(
            rendered,
            [
                (
                    Level::Info,
                    String::from("Service svc exited cleanly, will not restart"),
                ),
                (
                    Level::Error,
                    String::from("Service svc failed permanently after 5 restarts"),
                ),
                (
                    Level::Info,
                    String::from("Will restart svc (attempt 2/5) after 1s"),
                ),
            ]
        );
    }

    #[test]
    fn display_preserves_spawn_failure_messages() {
        // ARRANGE
        let failed = Observation::SpawnFailed {
            service: String::from("svc"),
            attempt: 1_u32,
            max_attempts: 5_u32,
            error: String::from("missing binary"),
        };
        let unknown = Observation::SpawnFailedUnknown {
            service: String::from("ghost"),
            error: String::from("not found"),
        };
        let stays = Observation::SpawnStaysFailed {
            service: String::from("svc"),
            error: String::from("missing binary"),
        };

        // ACT
        let rendered = [&failed, &unknown, &stays].map(text);

        // ASSERT
        assert_eq!(
            rendered,
            [
                (
                    Level::Error,
                    String::from("Failed to spawn service svc (attempt 1/5): missing binary"),
                ),
                (
                    Level::Error,
                    String::from("Failed to spawn unknown service ghost: not found"),
                ),
                (
                    Level::Error,
                    String::from("Service svc stays failed, last spawn error: missing binary"),
                ),
            ]
        );
    }

    #[test]
    fn display_preserves_notification_messages() {
        // ARRANGE
        let ready = Observation::ServiceReady {
            service: String::from("svc"),
        };
        let stopping = Observation::ServiceStopping {
            service: String::from("svc"),
            reason: String::from("shutdown"),
        };
        let unknown = Observation::UnknownNotificationService {
            service: String::from("ghost"),
        };
        let foreign = Observation::ForeignNotification {
            service: String::from("svc"),
            sender: 7_i32,
            tracked_pid: Some(42_i32),
        };
        let untracked = Observation::ForeignNotification {
            service: String::from("svc"),
            sender: 7_i32,
            tracked_pid: None,
        };

        // ACT
        let rendered = [&ready, &stopping, &unknown, &foreign, &untracked].map(text);

        // ASSERT
        assert_eq!(
            rendered,
            [
                (Level::Info, String::from("Service svc ready")),
                (Level::Info, String::from("Service svc stopping: shutdown"),),
                (
                    Level::Warn,
                    String::from("Notification from unknown service: ghost"),
                ),
                (
                    Level::Debug,
                    String::from("Ignoring notification from PID 7 for svc (tracked PID Some(42))"),
                ),
                (
                    Level::Debug,
                    String::from("Ignoring notification from PID 7 for svc (tracked PID None)"),
                ),
            ]
        );
    }

    #[test]
    fn status_observations_map_health_to_levels() {
        // ARRANGE
        let statuses = [
            (Health::Healthy, Level::Info),
            (Health::Degraded, Level::Warn),
            (Health::Unhealthy, Level::Error),
        ];

        // ACT
        let rendered = statuses.map(|(health, _)| Observation::ServiceStatus {
            service: String::from("svc"),
            text: String::from("message"),
            health,
        });

        // ASSERT
        for (observation, (health, expected_level)) in rendered.iter().zip(statuses) {
            assert_eq!(observation.level(), expected_level);
            assert_eq!(observation.to_string(), "Service svc status: message");
            assert!(matches!(
                *observation,
                Observation::ServiceStatus {
                    health: reported_health,
                    ..
                } if reported_health == health
            ));
        }
    }
}
