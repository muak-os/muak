//! Notify client for sending notifications to the supervisor.

use std::io;
use std::os::unix::net::UnixDatagram;

use granola_api::error::EncodeError;
use granola_api::notify::{Kind, MAX_DATAGRAM_SIZE, Message};

const DEFAULT_SOCKET: &str = "/run/services/granola-notify.sock";

/// Health status for a service status notification.
pub type Health = granola_api::Health;

/// Client for sending notifications to the supervisor.
pub struct Notifier {
    socket: UnixDatagram,
    service_name: String,
    socket_path: String,
}

impl Notifier {
    /// Creates a new notify client with default socket path.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying datagram socket cannot be created.
    pub fn new(service_name: &str) -> Result<Self, io::Error> {
        Self::new_with_socket(service_name, DEFAULT_SOCKET)
    }

    /// Notifies supervisor that service is ready.
    ///
    /// # Errors
    ///
    /// Returns an error if the notification cannot be delivered. Missing or
    /// unresponsive supervisors are tolerated and do not produce an error.
    /// Returns `io::ErrorKind::InvalidInput` if the encoded notification
    /// exceeds `MAX_DATAGRAM_SIZE`.
    pub fn ready(&self) -> Result<(), io::Error> {
        let notification = Message {
            service_name: &self.service_name,
            kind: Kind::Ready {
                pid: std::process::id(),
            },
        };

        self.send(&notification)
    }

    /// Sends status message to supervisor.
    ///
    /// # Errors
    ///
    /// Returns an error if the notification cannot be delivered. Missing or
    /// unresponsive supervisors are tolerated and do not produce an error.
    /// Returns `io::ErrorKind::InvalidInput` if the encoded notification
    /// exceeds `MAX_DATAGRAM_SIZE`.
    pub fn status(&self, message: &str, health: Health) -> Result<(), io::Error> {
        let notification = Message {
            service_name: &self.service_name,
            kind: Kind::StatusUpdate {
                status_text: message,
                health,
            },
        };

        self.send(&notification)
    }

    /// Notifies supervisor that service is stopping.
    ///
    /// # Errors
    ///
    /// Returns an error if the notification cannot be delivered. Missing or
    /// unresponsive supervisors are tolerated and do not produce an error.
    /// Returns `io::ErrorKind::InvalidInput` if the encoded notification
    /// exceeds `MAX_DATAGRAM_SIZE`.
    pub fn stopping(&self, reason: &str) -> Result<(), io::Error> {
        let notification = Message {
            service_name: &self.service_name,
            kind: Kind::Stopping { reason },
        };

        self.send(&notification)
    }

    /// Sends watchdog keepalive to supervisor.
    ///
    /// # Errors
    ///
    /// Returns an error if the notification cannot be delivered. Missing or
    /// unresponsive supervisors are tolerated and do not produce an error.
    /// Returns `io::ErrorKind::InvalidInput` if the encoded notification
    /// exceeds `MAX_DATAGRAM_SIZE`.
    pub fn watchdog(&self) -> Result<(), io::Error> {
        let notification = Message {
            service_name: &self.service_name,
            kind: Kind::Watchdog,
        };

        self.send(&notification)
    }

    fn new_with_socket(service_name: &str, socket_path: &str) -> Result<Self, io::Error> {
        let socket = UnixDatagram::unbound()?;
        Ok(Self {
            socket,
            service_name: service_name.to_owned(),
            socket_path: socket_path.to_owned(),
        })
    }

    fn send(&self, notification: &Message<'_>) -> Result<(), io::Error> {
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];
        let written = notification
            .encode(&mut buf)
            .map_err(|EncodeError::BufferTooSmall| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "notification exceeds maximum datagram size",
                )
            })?;
        let Some(bytes) = buf.get(..written) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "encoded notification exceeds datagram buffer",
            ));
        };
        match self.socket.send_to(bytes, &self.socket_path) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use granola_api::error::ParseHealthError;
    use tempfile::TempDir;

    use super::*;

    fn test_client_with_server(service: &str) -> (Notifier, UnixDatagram, TempDir) {
        let dir = TempDir::new().expect("Failed to create temp dir");
        let socket_path = dir.path().join("notify.sock");
        let server = UnixDatagram::bind(&socket_path).expect("Failed to bind");
        let client = Notifier::new_with_socket(service, socket_path.to_str().expect("valid path"))
            .expect("Failed to create client");
        (client, server, dir)
    }

    fn recv_message<'a>(
        socket: &UnixDatagram,
        buf: &'a mut [u8; MAX_DATAGRAM_SIZE],
    ) -> Message<'a> {
        let (len, _) = socket.recv_from(buf).expect("Failed to receive");
        let bytes = buf.get(..len).expect("received length within buffer");
        Message::decode(bytes).expect("Invalid notify message")
    }

    #[test]
    fn new_client() {
        // ACT
        let client = Notifier::new("test-service").expect("Failed to create client");

        // ASSERT
        assert_eq!(client.service_name, "test-service");
        assert_eq!(client.socket_path, DEFAULT_SOCKET);
    }

    #[test]
    fn new_client_with_custom_socket() {
        // ACT
        let client = Notifier::new_with_socket("test-service", "/tmp/test.sock")
            .expect("Failed to create client");

        // ASSERT
        assert_eq!(client.service_name, "test-service");
        assert_eq!(client.socket_path, "/tmp/test.sock");
    }

    #[test]
    fn ready_no_server() {
        // ARRANGE
        let dir = TempDir::new().expect("Failed to create temp dir");
        let socket_path = dir.path().join("nonexistent.sock");
        let client = Notifier::new_with_socket("test-service", socket_path.to_str().unwrap())
            .expect("Failed to create client");

        // ACT & ASSERT
        client
            .ready()
            .expect("ready should tolerate missing server");
    }

    #[test]
    fn status_no_server() {
        // ARRANGE
        let dir = TempDir::new().expect("Failed to create temp dir");
        let socket_path = dir.path().join("nonexistent.sock");
        let client = Notifier::new_with_socket("test-service", socket_path.to_str().unwrap())
            .expect("Failed to create client");

        // ACT & ASSERT
        client
            .status("Service is running", Health::Healthy)
            .expect("status should tolerate missing server");
    }

    #[test]
    fn stopping_no_server() {
        // ARRANGE
        let dir = TempDir::new().expect("Failed to create temp dir");
        let socket_path = dir.path().join("nonexistent.sock");
        let client = Notifier::new_with_socket("test-service", socket_path.to_str().unwrap())
            .expect("Failed to create client");

        // ACT & ASSERT
        client
            .stopping("Shutting down gracefully")
            .expect("stopping should tolerate missing server");
    }

    #[test]
    fn watchdog_no_server() {
        // ARRANGE
        let dir = TempDir::new().expect("Failed to create temp dir");
        let socket_path = dir.path().join("nonexistent.sock");
        let client = Notifier::new_with_socket("test-service", socket_path.to_str().unwrap())
            .expect("Failed to create client");

        // ACT & ASSERT
        client
            .watchdog()
            .expect("watchdog should tolerate missing server");
    }

    #[test]
    fn ready_message() {
        // ARRANGE
        let (client, server, _dir) = test_client_with_server("test-service");
        let pid = std::process::id();
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        // ACT
        client.ready().expect("Failed to send ready");

        // ASSERT
        let message = recv_message(&server, &mut buf);
        assert_eq!(
            message,
            Message {
                service_name: "test-service",
                kind: Kind::Ready { pid },
            }
        );
    }

    #[test]
    fn status_message() {
        // ARRANGE
        let (client, server, _dir) = test_client_with_server("test-service");
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        // ACT & ASSERT
        client
            .status("Service is healthy", Health::Healthy)
            .expect("Failed to send status");
        assert_eq!(
            recv_message(&server, &mut buf),
            Message {
                service_name: "test-service",
                kind: Kind::StatusUpdate {
                    status_text: "Service is healthy",
                    health: Health::Healthy,
                },
            }
        );

        client
            .status("Degraded", Health::Degraded)
            .expect("Failed to send status");
        assert_eq!(
            recv_message(&server, &mut buf),
            Message {
                service_name: "test-service",
                kind: Kind::StatusUpdate {
                    status_text: "Degraded",
                    health: Health::Degraded,
                },
            }
        );

        client
            .status("Down", Health::Unhealthy)
            .expect("Failed to send status");
        assert_eq!(
            recv_message(&server, &mut buf),
            Message {
                service_name: "test-service",
                kind: Kind::StatusUpdate {
                    status_text: "Down",
                    health: Health::Unhealthy,
                },
            }
        );
    }

    #[test]
    fn stopping_message() {
        // ARRANGE
        let (client, server, _dir) = test_client_with_server("test-service");
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        // ACT
        client.stopping("Received SIGTERM").expect("Failed to send");

        // ASSERT
        let message = recv_message(&server, &mut buf);
        assert_eq!(
            message,
            Message {
                service_name: "test-service",
                kind: Kind::Stopping {
                    reason: "Received SIGTERM",
                },
            }
        );
    }

    #[test]
    fn watchdog_message() {
        // ARRANGE
        let (client, server, _dir) = test_client_with_server("test-service");
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        // ACT
        client.watchdog().expect("Failed to send");

        // ASSERT
        let message = recv_message(&server, &mut buf);
        assert_eq!(
            message,
            Message {
                service_name: "test-service",
                kind: Kind::Watchdog,
            }
        );
    }

    #[test]
    fn multiple_notifications() {
        // ARRANGE
        let (client, server, _dir) = test_client_with_server("test-service");
        let pid = std::process::id();
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        // ACT
        client.ready().expect("Failed to send ready");
        client
            .status("Running", Health::Healthy)
            .expect("Failed to send status");
        client.watchdog().expect("Failed to send watchdog");

        // ASSERT
        assert_eq!(
            recv_message(&server, &mut buf),
            Message {
                service_name: "test-service",
                kind: Kind::Ready { pid },
            }
        );
        assert_eq!(
            recv_message(&server, &mut buf),
            Message {
                service_name: "test-service",
                kind: Kind::StatusUpdate {
                    status_text: "Running",
                    health: Health::Healthy,
                },
            }
        );
        assert_eq!(
            recv_message(&server, &mut buf),
            Message {
                service_name: "test-service",
                kind: Kind::Watchdog,
            }
        );
    }

    #[test]
    fn non_socket_path_is_tolerated() {
        // ARRANGE
        let dir = TempDir::new().expect("Failed to create temp dir");
        let path = dir.path().join("not-a-socket");
        fs::write(&path, "").expect("Failed to create file");
        let client = Notifier::new_with_socket("test-service", path.to_str().expect("valid path"))
            .expect("Failed to create client");

        // ACT
        let result = client.watchdog();

        // ASSERT
        result.expect("non-socket path should be tolerated");
    }

    #[test]
    fn health_from_str_roundtrip() {
        // ARRANGE
        let healths = [Health::Healthy, Health::Degraded, Health::Unhealthy];
        let unknown = "unknown";

        // ACT
        let mut roundtrips = [false; 3];
        for (roundtrip, health) in roundtrips.iter_mut().zip(healths) {
            *roundtrip = health.as_str().parse::<Health>() == Ok(health);
        }
        let unknown_result: Result<Health, ParseHealthError> = unknown.parse();

        // ASSERT
        assert_eq!(roundtrips, [true, true, true]);
        unknown_result.expect_err("unknown should not parse");
    }

    #[test]
    fn service_name_special_characters() {
        // ARRANGE
        let (_, server, dir) = test_client_with_server("placeholder");
        let socket_path = dir.path().join("notify.sock");
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        // ACT & ASSERT
        for name in ["service-dashes", "service.dots", "service_underscores"] {
            let client = Notifier::new_with_socket(name, socket_path.to_str().expect("valid path"))
                .expect("Failed to create client");
            client.watchdog().expect("Failed to send");
            let message = recv_message(&server, &mut buf);
            assert_eq!(
                message,
                Message {
                    service_name: name,
                    kind: Kind::Watchdog,
                }
            );
        }
    }

    #[test]
    fn long_status_message() {
        // ARRANGE
        let (client, server, _dir) = test_client_with_server("test");
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        // ACT
        let long_msg = "x".repeat(1000);
        client
            .status(&long_msg, Health::Healthy)
            .expect("Failed to send");

        // ASSERT
        let message = recv_message(&server, &mut buf);
        assert_eq!(
            message,
            Message {
                service_name: "test",
                kind: Kind::StatusUpdate {
                    status_text: &long_msg,
                    health: Health::Healthy,
                },
            }
        );
    }

    #[test]
    fn oversized_status_message_returns_error() {
        // ARRANGE
        let (client, server, _dir) = test_client_with_server("test");
        let long_msg =
            core::str::from_utf8(&[b'x'; MAX_DATAGRAM_SIZE]).expect("buffer is valid UTF-8");
        server
            .set_nonblocking(true)
            .expect("Failed to set nonblocking");

        // ACT
        let result = client.status(long_msg, Health::Healthy);

        // ASSERT
        let error = result.expect_err("oversized notification should be rejected");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];
        let recv_error = server
            .recv_from(&mut buf)
            .expect_err("oversized notification must not be sent");
        assert_eq!(recv_error.kind(), io::ErrorKind::WouldBlock);
    }
}
