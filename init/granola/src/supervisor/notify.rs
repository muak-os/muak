use core::mem::MaybeUninit;
use std::io::IoSliceMut;
use std::os::unix::net::UnixDatagram;
use std::path::Path;

use anyhow::{Context as _, Result};
use granola::runtime::notify::Health;
use rustix::cmsg_space;
use rustix::net::{self, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, sockopt};

use super::Supervisor;
use super::reaper::Reap;
use super::service::{ServiceState, ServiceStatus};
use super::spawner::Spawn;

/// Maximum size of a notification datagram.
const MAX_DATAGRAM_SIZE: usize = 4096;

/// Processed notification together with the kernel-verified pid that sent it.
pub(super) struct Notification {
    pub(super) sender: i32,
    pub(super) kind: ServiceNotification,
}

/// Processed notification ready for the supervisor to act on.
pub(super) enum ServiceNotification {
    Ready {
        service_name: String,
    },
    StatusUpdate {
        service_name: String,
        status_text: String,
        health: Health,
    },
    Stopping {
        service_name: String,
    },
}

impl ServiceNotification {
    fn service_name(&self) -> &str {
        match self {
            &Self::Ready { ref service_name }
            | &Self::StatusUpdate {
                ref service_name, ..
            }
            | &Self::Stopping { ref service_name } => service_name,
        }
    }
}

/// Listens for notifications from supervised services over a UNIX datagram socket.
pub(super) struct NotifyListener {
    socket: UnixDatagram,
}

impl NotifyListener {
    /// Creates a new listener bound to the notify socket in the given services directory.
    pub(super) fn new(services_dir: &Path) -> Result<Self> {
        let socket_path = services_dir.join("granola-notify.sock");
        drop(std::fs::remove_file(&socket_path));

        let socket = UnixDatagram::bind(&socket_path).context("Failed to bind notify socket")?;
        socket
            .set_nonblocking(true)
            .context("Failed to set notify socket to non-blocking")?;
        sockopt::set_socket_passcred(&socket, true)
            .context("Failed to enable sender credentials on notify socket")?;

        kmsg::info!("Supervisor listening on {}", socket_path.display());

        Ok(Self { socket })
    }

    /// Drains all pending notifications from the socket, each tagged with its sender pid.
    pub(super) fn poll(&self) -> Vec<Notification> {
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];
        let mut notifications = Vec::new();

        while let Some((len, sender)) = receive(&self.socket, &mut buf) {
            notifications.extend(decode(&buf, len, sender));
        }

        notifications
    }
}

/// Applies a single service notification to the corresponding service state.
pub(super) fn apply<S: Spawn, R: Reap>(
    supervisor: &mut Supervisor<S, R>,
    notification: Notification,
) {
    let Notification { sender, kind } = notification;
    let Some(state) = attributed(supervisor, kind.service_name(), sender) else {
        return;
    };
    match kind {
        ServiceNotification::Ready { .. } => apply_ready(state),
        ServiceNotification::StatusUpdate {
            status_text,
            health,
            ..
        } => apply_status_update(state, &status_text, health),
        ServiceNotification::Stopping { .. } => apply_stopping(state),
    }
}

/// Returns the state a notification may mutate, or `None` when its sender is not the tracked process.
pub(super) fn attributed<'a, S: Spawn, R: Reap>(
    supervisor: &'a mut Supervisor<S, R>,
    service_name: &str,
    sender: i32,
) -> Option<&'a mut ServiceState> {
    let Some(state) = supervisor.services.get_mut(service_name) else {
        kmsg::warn!("Notification from unknown service: {service_name}");
        return None;
    };
    if state.pid == Some(sender) {
        return Some(state);
    }
    kmsg::debug!(
        "Ignoring notification from PID {sender} for {service_name} (tracked PID {:?})",
        state.pid
    );
    None
}

fn receive(socket: &UnixDatagram, buf: &mut [u8]) -> Option<(usize, Option<i32>)> {
    let mut space = [MaybeUninit::<u8>::uninit(); cmsg_space!(ScmCredentials(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut iov = [IoSliceMut::new(buf)];

    let message = net::recvmsg(socket, &mut iov, &mut control, RecvFlags::empty()).ok()?;
    let sender = control.drain().find_map(|ancillary| {
        if let RecvAncillaryMessage::ScmCredentials(credentials) = ancillary {
            Some(credentials.pid.as_raw_nonzero().get())
        } else {
            None
        }
    });

    Some((message.bytes, sender))
}

fn decode(buf: &[u8], len: usize, sender: Option<i32>) -> Option<Notification> {
    let Some(sender) = sender else {
        kmsg::warn!("Dropping notification without kernel credentials");
        return None;
    };
    let kind = parse_notification(core::str::from_utf8(buf.get(..len)?).ok()?)?;

    Some(Notification { sender, kind })
}

const fn apply_ready(state: &mut ServiceState) {
    state.status = ServiceStatus::Ready;
    state.restart_count = 0;
}

fn apply_status_update(state: &mut ServiceState, status_text: &str, health: Health) {
    if state
        .last_status
        .as_ref()
        .is_some_and(|last| last.0 == status_text && last.1 == health)
    {
        return;
    }
    match health {
        Health::Healthy => kmsg::info!("Service {} status: {status_text}", state.service.name),
        Health::Degraded => kmsg::warn!("Service {} status: {status_text}", state.service.name),
        Health::Unhealthy => kmsg::error!("Service {} status: {status_text}", state.service.name),
    }
    state.last_status = Some((status_text.to_owned(), health));
    if health == Health::Healthy {
        if state.status == ServiceStatus::Degraded {
            state.status = ServiceStatus::Ready;
        }
    } else {
        state.status = ServiceStatus::Degraded;
    }
}

const fn apply_stopping(state: &mut ServiceState) {
    state.status = ServiceStatus::Stopping;
}

fn parse_notification(text: &str) -> Option<ServiceNotification> {
    let mut service_name: Option<&str> = None;
    let mut ready_pid: Option<u32> = None;
    let mut status_msg: Option<&str> = None;
    let mut health: Option<Health> = None;
    let mut stopping_reason: Option<&str> = None;
    let mut is_watchdog = false;

    for line in text.lines() {
        if let Some(name) = line.strip_prefix("SERVICE_NAME=") {
            service_name = Some(name);
        } else if let Some(pid_text) = line.strip_prefix("READY=") {
            ready_pid = pid_text.parse().ok();
        } else if let Some(status_text) = line.strip_prefix("STATUS=") {
            status_msg = Some(status_text);
        } else if let Some(health_text) = line.strip_prefix("HEALTH=") {
            health = health_text.parse().ok();
        } else if let Some(reason) = line.strip_prefix("STOPPING=") {
            stopping_reason = Some(reason);
        } else if line == "WATCHDOG=1" {
            is_watchdog = true;
        } else {
            // Unknown fields are ignored for forward compatibility.
        }
    }

    let name = service_name?.to_owned();

    if ready_pid.is_some() {
        kmsg::info!("Service {} ready", name);
        return Some(ServiceNotification::Ready { service_name: name });
    }

    if let Some(msg) = status_msg {
        let health = health.unwrap_or(Health::Healthy);
        return Some(ServiceNotification::StatusUpdate {
            service_name: name,
            status_text: msg.to_owned(),
            health,
        });
    }

    if let Some(reason) = stopping_reason {
        kmsg::info!("Service {} stopping: {}", name, reason);
        return Some(ServiceNotification::Stopping { service_name: name });
    }

    if is_watchdog {
        return None;
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_reports_kernel_verified_sender() {
        // ARRANGE
        let dir = tempfile::TempDir::new().expect("tempdir");
        let listener = NotifyListener::new(dir.path()).expect("listener");
        let socket_path = dir.path().join("granola-notify.sock");
        let sender_socket = UnixDatagram::unbound().expect("sender socket");
        let expected_pid = i32::try_from(std::process::id()).expect("pid fits in i32");
        let claimed_pid = 999_999_i32;

        // ACT
        sender_socket
            .send_to(b"SERVICE_NAME=myservice\nREADY=999999", &socket_path)
            .expect("send notification");
        let notifications = listener.poll();

        // ASSERT
        assert_eq!(notifications.len(), 1);
        let notification = notifications.first().expect("one notification");
        assert_eq!(notification.sender, expected_pid);
        assert_ne!(notification.sender, claimed_pid);
        assert!(matches!(
            notification.kind,
            ServiceNotification::Ready { .. }
        ));
    }

    #[test]
    fn ready_notification_parsed() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nREADY=42";

        // ACT
        let result = parse_notification(text);

        // ASSERT
        let Some(ServiceNotification::Ready { service_name }) = result else {
            panic!("expected Ready notification");
        };
        assert_eq!(service_name, "myservice");
    }

    #[test]
    fn ready_with_invalid_pid_falls_through() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nREADY=not-a-number";

        // ACT
        let result = parse_notification(text);

        // ASSERT
        assert!(result.is_none());
    }

    #[test]
    fn status_update_degraded_health() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nSTATUS=Things are bad\nHEALTH=degraded";

        // ACT
        let result = parse_notification(text);

        // ASSERT
        let Some(ServiceNotification::StatusUpdate {
            service_name,
            status_text,
            health,
        }) = result
        else {
            panic!("expected StatusUpdate notification");
        };
        assert_eq!(service_name, "myservice");
        assert_eq!(status_text, "Things are bad");
        assert_eq!(health, Health::Degraded);
    }

    #[test]
    fn status_update_healthy_is_forwarded() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nSTATUS=All good\nHEALTH=healthy";

        // ACT
        let result = parse_notification(text);

        // ASSERT
        let Some(ServiceNotification::StatusUpdate {
            status_text,
            health,
            ..
        }) = result
        else {
            panic!("expected StatusUpdate notification");
        };
        assert_eq!(status_text, "All good");
        assert_eq!(health, Health::Healthy);
    }

    #[test]
    fn status_update_unhealthy_is_forwarded() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nSTATUS=Very bad\nHEALTH=unhealthy";

        // ACT
        let result = parse_notification(text);

        // ASSERT
        let Some(ServiceNotification::StatusUpdate {
            status_text,
            health,
            ..
        }) = result
        else {
            panic!("expected StatusUpdate notification");
        };
        assert_eq!(status_text, "Very bad");
        assert_eq!(health, Health::Unhealthy);
    }

    #[test]
    fn status_without_health_defaults_to_healthy() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nSTATUS=Some status";

        // ACT
        let result = parse_notification(text);

        // ASSERT
        let Some(ServiceNotification::StatusUpdate { health, .. }) = result else {
            panic!("expected StatusUpdate notification");
        };
        assert_eq!(health, Health::Healthy);
    }

    #[test]
    fn stopping_notification_parsed() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nSTOPPING=graceful shutdown";

        // ACT
        let result = parse_notification(text);

        // ASSERT
        let Some(ServiceNotification::Stopping { service_name }) = result else {
            panic!("expected Stopping notification");
        };
        assert_eq!(service_name, "myservice");
    }

    #[test]
    fn watchdog_only_returns_none() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nWATCHDOG=1";

        // ACT
        let result = parse_notification(text);

        // ASSERT
        assert!(result.is_none());
    }

    #[test]
    fn missing_service_name_returns_none() {
        // ARRANGE
        let text = "READY=42";

        // ACT
        let result = parse_notification(text);

        // ASSERT
        assert!(result.is_none());
    }

    #[test]
    fn empty_text_returns_none() {
        // ARRANGE
        let text = "";

        // ACT
        let result = parse_notification(text);

        // ASSERT
        assert!(result.is_none());
    }

    #[test]
    fn ready_takes_priority_over_status() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nREADY=1\nSTATUS=Also present\nHEALTH=degraded";

        // ACT
        let result = parse_notification(text);

        // ASSERT
        assert!(matches!(result, Some(ServiceNotification::Ready { .. })));
    }

    #[test]
    fn all_fields_but_no_service_name_returns_none() {
        // ARRANGE
        let text = "READY=1\nSTATUS=msg\nHEALTH=degraded\nSTOPPING=reason\nWATCHDOG=1";

        // ACT
        let result = parse_notification(text);

        // ASSERT
        assert!(result.is_none());
    }
}
