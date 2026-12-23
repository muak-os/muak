mod datagram;

use core::mem::MaybeUninit;
use std::collections::HashMap;
use std::io::{self, IoSliceMut};
use std::os::unix::net::UnixDatagram;
use std::path::Path;

use anyhow::{Context as _, Result};
use granola_api::Health;
use rustix::cmsg_space;
use rustix::net::{self, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, sockopt};
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;

use super::service::ServiceState;

/// Maximum size of a notification datagram.
const MAX_DATAGRAM_SIZE: usize = 4096;

/// Processed notification together with the kernel-verified pid that sent it.
pub(super) struct Notification<'a> {
    pub(super) sender: i32,
    pub(super) kind: ServiceNotification<'a>,
}

/// Processed notification ready for the supervisor to act on.
pub(super) enum ServiceNotification<'a> {
    Ready {
        service_name: &'a str,
    },
    StatusUpdate {
        service_name: &'a str,
        status_text: &'a str,
        health: Health,
    },
    Stopping {
        service_name: &'a str,
    },
}

impl ServiceNotification<'_> {
    const fn service_name(&self) -> &str {
        match self {
            &Self::Ready { service_name }
            | &Self::StatusUpdate { service_name, .. }
            | &Self::Stopping { service_name } => service_name,
        }
    }
}

/// Listens for notifications from supervised services over a UNIX datagram socket.
pub(super) struct Listener {
    socket: AsyncFd<UnixDatagram>,
}

impl Listener {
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

        // SAFETY: `socket` uniquely owns the descriptor and stays open for the lifetime of
        // the `AsyncFd`, so the registered descriptor remains valid and unchanged.
        let socket = unsafe { AsyncFd::register(socket) }.map_err(io::Error::from)?;

        Ok(Self { socket })
    }

    /// Resolves once at least one notification datagram is pending on the socket.
    pub(super) async fn wait_readable(&self) {
        if let Err(error) = self.socket.readable().await {
            kmsg::error!("Failed to wait for notify readiness: {error}");
        }
    }

    /// Drains all pending datagrams, applying each one, and reports whether any was applied.
    pub(super) fn drain<F>(&self, mut apply: F) -> bool
    where
        F: FnMut(Notification<'_>),
    {
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];
        let mut received = false;

        // Ends on `WouldBlock`, which clears readiness so the next `wait_readable` blocks.
        let _readiness: io::Result<()> = self.socket.try_io(Interest::READABLE, |socket| {
            received = drain_ready(socket, &mut buf, &mut apply);

            Err(io::ErrorKind::WouldBlock.into())
        });

        received
    }

    /// Drains all pending notifications into `services`, reporting whether any was received.
    pub(super) fn drain_services(&self, services: &mut HashMap<String, ServiceState>) -> bool {
        self.drain(|notification| apply(services, notification))
    }
}

fn drain_ready<F>(socket: &UnixDatagram, buf: &mut [u8], apply: &mut F) -> bool
where
    F: FnMut(Notification<'_>),
{
    let mut received = false;
    while let Some(message) = receive(socket, buf) {
        received |= deliver(buf, message, apply);
    }

    received
}

fn deliver<F>(buf: &[u8], message: (usize, Option<i32>), apply: &mut F) -> bool
where
    F: FnMut(Notification<'_>),
{
    let (len, sender) = message;
    let Some(notification) = decode(buf, len, sender) else {
        return false;
    };
    apply(notification);

    true
}

// Applies a single service notification to the corresponding service state.
fn apply(services: &mut HashMap<String, ServiceState>, notification: Notification<'_>) {
    let Notification { sender, kind } = notification;
    let Some(state) = attributed(services, kind.service_name(), sender) else {
        return;
    };
    match kind {
        ServiceNotification::Ready { .. } => {
            state.mark_ready();
        }
        ServiceNotification::StatusUpdate {
            status_text,
            health,
            ..
        } => apply_status_update(state, status_text, health),
        ServiceNotification::Stopping { .. } => {
            state.mark_stopping();
        }
    }
}

// Returns the state a notification may mutate, or `None` when its sender is not the tracked process.
fn attributed<'a>(
    services: &'a mut HashMap<String, ServiceState>,
    service_name: &str,
    sender: i32,
) -> Option<&'a mut ServiceState> {
    let Some(state) = services.get_mut(service_name) else {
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

fn decode(buf: &[u8], len: usize, sender: Option<i32>) -> Option<Notification<'_>> {
    let Some(sender) = sender else {
        kmsg::warn!("Dropping notification without kernel credentials");
        return None;
    };
    let kind = datagram::parse(core::str::from_utf8(buf.get(..len)?).ok()?)?;

    Some(Notification { sender, kind })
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
        state.mark_healthy();
    } else {
        state.mark_degraded();
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use granola_api::service::Status;

    use super::super::service::Service;
    use super::datagram::parse as parse_notification;
    use super::*;

    const TRACKED_PID: i32 = 4242;

    fn ignore(_notification: Notification<'_>) {}

    fn capture_first(listener: &Listener) -> (bool, i32, String, bool) {
        let mut sender = 0_i32;
        let mut service_name = String::new();
        let mut is_ready = false;
        let received = listener.drain(|notification| {
            sender = notification.sender;
            service_name = notification.kind.service_name().to_owned();
            is_ready = matches!(notification.kind, ServiceNotification::Ready { .. });
        });

        (received, sender, service_name, is_ready)
    }

    fn capture_count_and_last(listener: &Listener) -> (bool, u32, String) {
        let mut count = 0_u32;
        let mut last_name = String::new();
        let received = listener.drain(|notification| {
            count = count.saturating_add(1);
            last_name = notification.kind.service_name().to_owned();
        });

        (received, count, last_name)
    }

    fn state(name: &str, pid: Option<i32>) -> ServiceState {
        let mut state = ServiceState::new(Service {
            name: name.to_owned(),
            command: String::new(),
            depends_on: Vec::new(),
            sandbox: None,
        });
        state.pid = pid;
        state
    }

    fn services(names: &[&str], pid: Option<i32>) -> HashMap<String, ServiceState> {
        names
            .iter()
            .map(|name| ((*name).to_owned(), state(name, pid)))
            .collect()
    }

    fn notification(sender: i32, kind: ServiceNotification<'_>) -> Notification<'_> {
        Notification { sender, kind }
    }

    #[tokio::test]
    async fn drain_reports_kernel_verified_sender() {
        // ARRANGE
        let dir = tempfile::TempDir::new().expect("tempdir");
        let listener = Listener::new(dir.path()).expect("listener");
        let socket_path = dir.path().join("granola-notify.sock");
        let sender_socket = UnixDatagram::unbound().expect("sender socket");
        let expected_pid = i32::try_from(std::process::id()).expect("pid fits in i32");
        let claimed_pid = 999_999_i32;
        sender_socket
            .send_to(b"SERVICE_NAME=myservice\nREADY=999999", &socket_path)
            .expect("send notification");

        // ACT
        listener.wait_readable().await;
        let (received, sender, service_name, is_ready) = capture_first(&listener);

        // ASSERT
        assert!(received);
        assert_eq!(sender, expected_pid);
        assert_ne!(sender, claimed_pid);
        assert_eq!(service_name, "myservice");
        assert!(is_ready);
    }

    #[tokio::test]
    async fn wait_readable_pends_without_datagrams() {
        // ARRANGE
        let dir = tempfile::TempDir::new().expect("tempdir");
        let listener = Listener::new(dir.path()).expect("listener");
        let wait = tokio::time::timeout(Duration::from_millis(50), listener.wait_readable());

        // ACT
        let outcome = wait.await;

        // ASSERT
        assert!(
            outcome.is_err(),
            "readiness must not fire without a pending datagram"
        );
    }

    #[tokio::test]
    async fn drain_applies_every_pending_datagram() {
        // ARRANGE
        let dir = tempfile::TempDir::new().expect("tempdir");
        let listener = Listener::new(dir.path()).expect("listener");
        let socket_path = dir.path().join("granola-notify.sock");
        let sender_socket = UnixDatagram::unbound().expect("sender socket");
        sender_socket
            .send_to(b"SERVICE_NAME=one\nREADY=1", &socket_path)
            .expect("send first notification");
        sender_socket
            .send_to(b"SERVICE_NAME=two\nREADY=1", &socket_path)
            .expect("send second notification");

        // ACT
        listener.wait_readable().await;
        let (received, count, last_name) = capture_count_and_last(&listener);

        // ASSERT
        assert!(received);
        assert_eq!(count, 2);
        assert!(last_name == "one" || last_name == "two", "got {last_name}");
    }

    #[tokio::test]
    async fn drain_reports_nothing_for_an_ignored_datagram() {
        // ARRANGE
        let dir = tempfile::TempDir::new().expect("tempdir");
        let listener = Listener::new(dir.path()).expect("listener");
        let socket_path = dir.path().join("granola-notify.sock");
        let sender_socket = UnixDatagram::unbound().expect("sender socket");
        sender_socket
            .send_to(b"SERVICE_NAME=myservice\nWATCHDOG=1", &socket_path)
            .expect("send watchdog");

        // ACT
        listener.wait_readable().await;
        let received = listener.drain(ignore);

        // ASSERT
        assert!(!received);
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

    #[test]
    fn apply_notification_ready_sets_status_and_resets_count() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        services.get_mut("svc").expect("svc exists").restart_count = 3;

        // ACT
        apply(
            &mut services,
            notification(
                TRACKED_PID,
                ServiceNotification::Ready {
                    service_name: "svc",
                },
            ),
        );

        // ASSERT
        let state = services.get("svc").expect("svc exists");
        assert_eq!(state.status(), &Status::Ready);
        assert_eq!(state.restart_count, 0);
    }

    #[test]
    fn apply_notification_ready_unknown_service_does_not_panic() {
        // ARRANGE
        let mut services = HashMap::new();

        // ACT
        apply(
            &mut services,
            notification(
                1,
                ServiceNotification::Ready {
                    service_name: "ghost",
                },
            ),
        );

        // ASSERT
        assert!(
            !services.contains_key("ghost"),
            "an unknown service must not be created"
        );
    }

    #[test]
    fn stale_ready_notification_is_ignored() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        services.get_mut("svc").expect("svc exists").restart_count = 3;
        let stale = notification(
            TRACKED_PID + 1_i32,
            ServiceNotification::Ready {
                service_name: "svc",
            },
        );
        let live = notification(
            TRACKED_PID,
            ServiceNotification::Ready {
                service_name: "svc",
            },
        );

        // ACT
        apply(&mut services, stale);
        let after_stale = services
            .get("svc")
            .map(|state| (state.status().clone(), state.restart_count));
        apply(&mut services, live);

        // ASSERT
        assert_eq!(after_stale, Some((Status::Pending, 3)));
        let ready_state = services.get("svc").expect("svc exists");
        assert_eq!(ready_state.status(), &Status::Ready);
        assert_eq!(ready_state.restart_count, 0);
    }

    #[test]
    fn apply_notification_status_update_sets_degraded() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));

        // ACT
        apply(
            &mut services,
            notification(
                TRACKED_PID,
                ServiceNotification::StatusUpdate {
                    service_name: "svc",
                    status_text: "Sync failed",
                    health: Health::Degraded,
                },
            ),
        );

        // ASSERT
        assert_eq!(
            services.get("svc").expect("svc exists").status(),
            &Status::Degraded
        );
    }

    #[test]
    fn apply_healthy_status_update_preserves_lifecycle_status() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));

        // ACT
        apply(
            &mut services,
            notification(
                TRACKED_PID,
                ServiceNotification::StatusUpdate {
                    service_name: "svc",
                    status_text: "Synchronized",
                    health: Health::Healthy,
                },
            ),
        );

        // ASSERT
        let state = services.get("svc").expect("svc exists");
        assert_eq!(state.status(), &Status::Pending);
        assert_eq!(
            state.last_status,
            Some(("Synchronized".to_owned(), Health::Healthy))
        );
    }

    #[test]
    fn apply_identical_status_update_deduplicates_last_status() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        let status_update = notification(
            TRACKED_PID,
            ServiceNotification::StatusUpdate {
                service_name: "svc",
                status_text: "Synchronized",
                health: Health::Healthy,
            },
        );
        let repeated = notification(
            TRACKED_PID,
            ServiceNotification::StatusUpdate {
                service_name: "svc",
                status_text: "Synchronized",
                health: Health::Healthy,
            },
        );

        // ACT
        apply(&mut services, status_update);
        let first = services.get("svc").expect("svc exists").last_status.clone();
        apply(&mut services, repeated);

        // ASSERT
        let state = services.get("svc").expect("svc exists");
        assert_eq!(first, Some(("Synchronized".to_owned(), Health::Healthy)));
        assert_eq!(state.last_status, first);
    }

    #[test]
    fn apply_healthy_status_after_degraded_restores_ready() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));
        apply(
            &mut services,
            notification(
                TRACKED_PID,
                ServiceNotification::StatusUpdate {
                    service_name: "svc",
                    status_text: "Sync failed",
                    health: Health::Degraded,
                },
            ),
        );

        // ACT
        apply(
            &mut services,
            notification(
                TRACKED_PID,
                ServiceNotification::StatusUpdate {
                    service_name: "svc",
                    status_text: "Synchronized",
                    health: Health::Healthy,
                },
            ),
        );

        // ASSERT
        assert_eq!(
            services.get("svc").expect("svc exists").status(),
            &Status::Ready
        );
    }

    #[test]
    fn apply_notification_stopping_sets_stopping() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));

        // ACT
        apply(
            &mut services,
            notification(
                TRACKED_PID,
                ServiceNotification::Stopping {
                    service_name: "svc",
                },
            ),
        );

        // ASSERT
        assert_eq!(
            services.get("svc").expect("svc exists").status(),
            &Status::Stopping
        );
    }

    #[test]
    fn attributed_accepts_the_tracked_pid() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));

        // ACT
        let state = attributed(&mut services, "svc", TRACKED_PID);

        // ASSERT
        assert_eq!(state.map(|state| state.service.name.as_str()), Some("svc"));
    }

    #[test]
    fn attributed_rejects_a_foreign_pid() {
        // ARRANGE
        let mut services = services(&["svc"], Some(TRACKED_PID));

        // ACT
        let state = attributed(&mut services, "svc", TRACKED_PID + 1);

        // ASSERT
        assert!(state.is_none());
    }

    #[test]
    fn attributed_rejects_an_untracked_service() {
        // ARRANGE
        let mut services = services(&["svc"], None);

        // ACT
        let state = attributed(&mut services, "svc", TRACKED_PID);

        // ASSERT
        assert!(state.is_none());
    }

    #[test]
    fn attributed_rejects_an_unknown_service() {
        // ARRANGE
        let mut services = HashMap::new();

        // ACT
        let state = attributed(&mut services, "ghost", TRACKED_PID);

        // ASSERT
        assert!(state.is_none());
        assert!(!services.contains_key("ghost"));
    }
}
