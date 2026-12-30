//! UNIX datagram notify listener with kernel-verified sender credentials.

use core::mem::MaybeUninit;
use std::io::{self, IoSliceMut};
use std::os::unix::net::UnixDatagram;
use std::path::Path;

use anyhow::{Context as _, Result};
use granola_api::notify;
use rustix::cmsg_space;
use rustix::net::{self, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, sockopt};
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;

use crate::socket::bind;

/// Decoded notify message paired with the kernel-verified sender PID.
#[derive(Clone, Copy)]
pub(crate) struct Notification<'a> {
    pub(crate) sender: i32,
    pub(crate) message: notify::Message<'a>,
}

/// Nonblocking UNIX datagram listener for service notifications.
pub(crate) struct Listener {
    socket: AsyncFd<UnixDatagram>,
}

impl Listener {
    /// Binds the notify socket inside `services_dir`.
    pub(crate) fn new(services_dir: &Path) -> Result<Self> {
        let socket_path = services_dir.join("granola-notify.sock");
        bind::remove_stale(&socket_path)?;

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

    /// Waits until the listener socket becomes readable.
    pub(crate) async fn wait_readable(&self) {
        if let Err(error) = self.socket.readable().await {
            kmsg::error!("Failed to wait for notify readiness: {error}");
        }
    }

    /// Drains every pending datagram, passing decoded notifications to `apply`.
    pub(crate) fn drain<F>(&self, mut apply: F) -> bool
    where
        F: FnMut(Notification<'_>),
    {
        let mut buf = [0_u8; notify::MAX_DATAGRAM_SIZE];
        let mut received = false;

        let _readiness: io::Result<()> = self.socket.try_io(Interest::READABLE, |socket| {
            received = drain_ready(socket, &mut buf, &mut apply);

            Err(io::ErrorKind::WouldBlock.into())
        });

        received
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
    let message = notify::Message::decode(buf.get(..len)?).ok()?;
    if matches!(message.kind, notify::Kind::Watchdog) {
        return None;
    }

    Some(Notification { sender, message })
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::*;

    fn ignore(_notification: Notification<'_>) {}

    fn send(socket: &UnixDatagram, socket_path: &Path, message: notify::Message<'_>) {
        let mut buf = [0_u8; notify::MAX_DATAGRAM_SIZE];
        let len = message.encode(&mut buf).expect("buffer is large enough");
        socket
            .send_to(
                buf.get(..len).expect("encoded bytes in buffer"),
                socket_path,
            )
            .expect("send notification");
    }

    fn send_raw(socket: &UnixDatagram, socket_path: &Path, bytes: &[u8]) {
        socket
            .send_to(bytes, socket_path)
            .expect("send raw datagram");
    }

    fn capture_first(listener: &Listener) -> (bool, i32, String, bool) {
        let mut sender = 0_i32;
        let mut name = String::new();
        let mut is_ready = false;
        let received = listener.drain(|notification| {
            sender = notification.sender;
            name = notification.message.service_name.to_owned();
            is_ready = matches!(notification.message.kind, notify::Kind::Ready { .. });
        });

        (received, sender, name, is_ready)
    }

    fn capture_count_and_last(listener: &Listener) -> (bool, u32, String) {
        let mut count = 0_u32;
        let mut last_name = String::new();
        let received = listener.drain(|notification| {
            count = count.saturating_add(1);
            last_name = notification.message.service_name.to_owned();
        });

        (received, count, last_name)
    }

    #[tokio::test]
    async fn drain_reports_kernel_verified_sender() {
        // ARRANGE
        let dir = tempfile::TempDir::new().expect("tempdir");
        let listener = Listener::new(dir.path()).expect("listener");
        let socket_path = dir.path().join("granola-notify.sock");
        let sender_socket = UnixDatagram::unbound().expect("sender socket");
        let expected_pid = i32::try_from(std::process::id()).expect("pid fits in i32");
        let claimed_pid = 999_999_u32;
        send(
            &sender_socket,
            &socket_path,
            notify::Message {
                service_name: "myservice",
                kind: notify::Kind::Ready { pid: claimed_pid },
            },
        );

        // ACT
        listener.wait_readable().await;
        let (received, sender, service_name, is_ready) = capture_first(&listener);

        // ASSERT
        assert!(received);
        assert_eq!(sender, expected_pid);
        assert_ne!(u32::try_from(sender).expect("pid fits in u32"), claimed_pid);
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
        send(
            &sender_socket,
            &socket_path,
            notify::Message {
                service_name: "one",
                kind: notify::Kind::Ready { pid: 1 },
            },
        );
        send(
            &sender_socket,
            &socket_path,
            notify::Message {
                service_name: "two",
                kind: notify::Kind::Ready { pid: 1 },
            },
        );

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
        send(
            &sender_socket,
            &socket_path,
            notify::Message {
                service_name: "myservice",
                kind: notify::Kind::Watchdog,
            },
        );

        // ACT
        listener.wait_readable().await;
        let received = listener.drain(ignore);

        // ASSERT
        assert!(!received);
    }

    #[tokio::test]
    async fn drain_drops_malformed_datagram() {
        // ARRANGE
        let dir = tempfile::TempDir::new().expect("tempdir");
        let listener = Listener::new(dir.path()).expect("listener");
        let socket_path = dir.path().join("granola-notify.sock");
        let sender_socket = UnixDatagram::unbound().expect("sender socket");
        send_raw(&sender_socket, &socket_path, b"not a valid notify message");

        // ACT
        listener.wait_readable().await;
        let received = listener.drain(ignore);

        // ASSERT
        assert!(!received);
    }

    #[test]
    fn new_refuses_a_regular_file() {
        // ARRANGE
        let dir = tempfile::TempDir::new().expect("tempdir");
        let socket_path = dir.path().join("granola-notify.sock");
        std::fs::write(&socket_path, b"keep").expect("write regular file");

        // ACT
        let result = Listener::new(dir.path());

        // ASSERT
        let Err(error) = result else {
            panic!("regular file must be refused");
        };
        assert!(
            error.to_string().contains("not a UNIX socket"),
            "unexpected error: {error}"
        );
        assert_eq!(std::fs::read(&socket_path).unwrap(), b"keep");
    }

    #[test]
    fn decode_drops_message_without_kernel_credentials() {
        // ARRANGE
        let message = notify::Message {
            service_name: "myservice",
            kind: notify::Kind::Ready { pid: 1 },
        };
        let mut buf = [0_u8; notify::MAX_DATAGRAM_SIZE];
        let len = message.encode(&mut buf).expect("buffer is large enough");

        // ACT
        let decoded = decode(&buf, len, None);

        // ASSERT
        assert!(decoded.is_none());
    }

    #[test]
    fn decode_drops_invalid_utf8_payload() {
        // ARRANGE
        let bytes = [0xff_u8, 0xfe];

        // ACT
        let decoded = decode(&bytes, bytes.len(), Some(1_i32));

        // ASSERT
        assert!(decoded.is_none());
    }

    #[test]
    fn decode_drops_malformed_message_payload() {
        // ARRANGE
        let bytes = b"not a valid notify message";

        // ACT
        let decoded = decode(bytes, bytes.len(), Some(1_i32));

        // ASSERT
        assert!(decoded.is_none());
    }

    #[test]
    fn decode_drops_watchdog_message() {
        // ARRANGE
        let message = notify::Message {
            service_name: "myservice",
            kind: notify::Kind::Watchdog,
        };
        let mut buf = [0_u8; notify::MAX_DATAGRAM_SIZE];
        let len = message.encode(&mut buf).expect("buffer is large enough");

        // ACT
        let decoded = decode(&buf, len, Some(7_i32));

        // ASSERT
        assert!(decoded.is_none());
    }

    #[test]
    fn decode_returns_decoded_notification_with_sender() {
        // ARRANGE
        let message = notify::Message {
            service_name: "myservice",
            kind: notify::Kind::Ready { pid: 42 },
        };
        let mut buf = [0_u8; notify::MAX_DATAGRAM_SIZE];
        let len = message.encode(&mut buf).expect("buffer is large enough");

        // ACT
        let decoded = decode(&buf, len, Some(7_i32));

        // ASSERT
        let decoded = decoded.expect("valid notification");
        assert_eq!(decoded.sender, 7_i32);
        assert_eq!(decoded.message.service_name, "myservice");
        assert!(matches!(
            decoded.message.kind,
            notify::Kind::Ready { pid: 42 }
        ));
    }
}
