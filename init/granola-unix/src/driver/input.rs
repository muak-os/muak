//! Owned driver inputs, effects, notifications, clock, and observation logging.

use core::time::Duration;

use granola_api::log::Level;
use granola_api::{Health, notify};
use granola_supervisor::observation::Observation;
use granola_supervisor::runtime::{Effect, Input};
use granola_supervisor::time::Time;
use tokio::time::Instant;

use crate::notify::Notification;

// Owned notification event retaining the kernel-verified sender.
pub(super) enum OwnedNotification {
    Ready {
        sender: i32,
        service: String,
        pid: u32,
    },
    StatusUpdate {
        sender: i32,
        service: String,
        status_text: String,
        health: Health,
    },
    Stopping {
        sender: i32,
        service: String,
        reason: String,
    },
}

// Owned input event fed into the supervisor step machine.
pub(super) enum Event {
    Start,
    Timer,
    Spawned {
        name: String,
        pid: i32,
    },
    SpawnFailed {
        name: String,
        error: String,
    },
    Exited {
        name: String,
        pid: i32,
        exit_code: Option<i32>,
        signal: Option<i32>,
    },
    Notification(OwnedNotification),
}

// Owned effect requested by the supervisor.
pub(super) enum PendingEffect {
    Spawn { name: String, command: String },
    ReleaseCgroup(String),
    PublishStatus,
}

// Monotonic clock mapped to supervisor millisecond time.
pub(super) struct Clock {
    origin: Instant,
}

impl Clock {
    pub(super) fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }

    pub(super) fn now(&self) -> Time {
        let millis = u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX);

        Time::from_millis(millis)
    }

    pub(super) fn deadline(&self, due: Time) -> Instant {
        let delay = Duration::from_millis(due.as_millis());

        self.origin.checked_add(delay).unwrap_or_else(Instant::now)
    }
}

impl Event {
    pub(super) fn as_input(&self) -> Input<'_> {
        match *self {
            Self::Start => Input::Start,
            Self::Timer => Input::Timer,
            Self::Spawned { ref name, pid } => Input::Spawned { name, pid },
            Self::SpawnFailed {
                ref name,
                ref error,
            } => Input::SpawnFailed { name, error },
            Self::Exited {
                ref name,
                pid,
                exit_code,
                signal,
            } => Input::Exited {
                name,
                pid,
                exit_code,
                signal,
            },
            Self::Notification(ref notification) => notification.as_input(),
        }
    }
}

impl OwnedNotification {
    pub(super) fn from_api(notification: Notification<'_>) -> Option<Self> {
        let Notification { sender, message } = notification;
        match message.kind {
            notify::Kind::Ready { pid } => Some(Self::Ready {
                sender,
                service: message.service_name.to_owned(),
                pid,
            }),
            notify::Kind::StatusUpdate {
                status_text,
                health,
            } => Some(Self::StatusUpdate {
                sender,
                service: message.service_name.to_owned(),
                status_text: status_text.to_owned(),
                health,
            }),
            notify::Kind::Stopping { reason } => Some(Self::Stopping {
                sender,
                service: message.service_name.to_owned(),
                reason: reason.to_owned(),
            }),
            notify::Kind::Watchdog => None,
        }
    }

    fn as_input(&self) -> Input<'_> {
        match *self {
            Self::Ready {
                sender,
                ref service,
                pid,
            } => Input::Notification {
                sender,
                message: notify::Message {
                    service_name: service,
                    kind: notify::Kind::Ready { pid },
                },
            },
            Self::StatusUpdate {
                sender,
                ref service,
                ref status_text,
                health,
            } => Input::Notification {
                sender,
                message: notify::Message {
                    service_name: service,
                    kind: notify::Kind::StatusUpdate {
                        status_text,
                        health,
                    },
                },
            },
            Self::Stopping {
                sender,
                ref service,
                ref reason,
            } => Input::Notification {
                sender,
                message: notify::Message {
                    service_name: service,
                    kind: notify::Kind::Stopping { reason },
                },
            },
        }
    }
}

impl PendingEffect {
    pub(super) fn from_effect(effect: Effect<'_>) -> Self {
        match effect {
            Effect::Spawn { name, command } => Self::Spawn {
                name: name.to_owned(),
                command: command.to_owned(),
            },
            Effect::ReleaseCgroup { name } => Self::ReleaseCgroup(name.to_owned()),
            Effect::PublishStatus => Self::PublishStatus,
        }
    }
}

pub(super) async fn wait(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline).await;
    }
}

pub(super) fn log_observation(observation: &Observation) {
    match observation.level() {
        Level::Error => {
            kmsg::error!("{observation}");
        }
        Level::Warn => {
            kmsg::warn!("{observation}");
        }
        Level::Info => {
            kmsg::info!("{observation}");
        }
        Level::Debug => {
            kmsg::debug!("{observation}");
        }
    }
}
