//! Shared notify wire protocol between services and the supervisor.

use core::fmt::{self, Write as _};

use crate::Health;

/// Maximum size of a notify datagram in bytes.
pub const MAX_DATAGRAM_SIZE: usize = 4096;

/// Borrowed notify message exchanged over the supervisor socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message<'a> {
    /// Service finished initialization and is ready to serve.
    Ready {
        /// Name of the notifying service.
        service_name: &'a str,
        /// Process identifier claimed by the service.
        pid: u32,
    },
    /// Service reports a status update and its current health.
    StatusUpdate {
        /// Name of the notifying service.
        service_name: &'a str,
        /// Human readable status text.
        status_text: &'a str,
        /// Health reported alongside the status text.
        health: Health,
    },
    /// Service is shutting down.
    Stopping {
        /// Name of the notifying service.
        service_name: &'a str,
        /// Reason for the shutdown.
        reason: &'a str,
    },
    /// Service watchdog keepalive.
    Watchdog {
        /// Name of the notifying service.
        service_name: &'a str,
    },
}

impl Message<'_> {
    /// Encodes this message into `buf` using the canonical wire format.
    pub fn encode(&self, buf: &mut [u8]) -> Option<usize> {
        let mut writer = Writer::new(buf);
        match *self {
            Self::Ready { service_name, pid } => {
                write!(writer, "SERVICE_NAME={service_name}\nREADY={pid}").ok()?;
            }
            Self::StatusUpdate {
                service_name,
                status_text,
                health,
            } => {
                write!(
                    writer,
                    "SERVICE_NAME={service_name}\nSTATUS={status_text}\nHEALTH={}",
                    health.as_str()
                )
                .ok()?;
            }
            Self::Stopping {
                service_name,
                reason,
            } => {
                write!(writer, "SERVICE_NAME={service_name}\nSTOPPING={reason}").ok()?;
            }
            Self::Watchdog { service_name } => {
                write!(writer, "SERVICE_NAME={service_name}\nWATCHDOG=1").ok()?;
            }
        }
        Some(writer.len)
    }
}

struct Writer<'b> {
    bytes: &'b mut [u8],
    len: usize,
}

impl<'b> Writer<'b> {
    const fn new(bytes: &'b mut [u8]) -> Self {
        Self { bytes, len: 0 }
    }

    fn push_str(&mut self, text: &str) -> Option<()> {
        let end = self.len.checked_add(text.len())?;
        let dest = self.bytes.get_mut(self.len..end)?;
        dest.copy_from_slice(text.as_bytes());
        self.len = end;
        Some(())
    }
}

impl fmt::Write for Writer<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s).ok_or(fmt::Error)
    }
}

/// Decodes a borrowed notify message from a datagram payload.
#[must_use = "decoded messages are the purpose of parsing"]
pub fn decode(text: &str) -> Option<Message<'_>> {
    let mut service_name: Option<&str> = None;
    let mut ready_pid: Option<u32> = None;
    let mut status_text: Option<&str> = None;
    let mut health: Option<Health> = None;
    let mut stopping_reason: Option<&str> = None;
    let mut is_watchdog = false;

    for line in text.lines() {
        if let Some(name) = line.strip_prefix("SERVICE_NAME=") {
            service_name = Some(name);
        } else if let Some(pid_text) = line.strip_prefix("READY=") {
            ready_pid = pid_text.parse().ok();
        } else if let Some(status) = line.strip_prefix("STATUS=") {
            status_text = Some(status);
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

    let service_name = service_name?;

    if let Some(pid) = ready_pid {
        return Some(Message::Ready { service_name, pid });
    }
    if let Some(status_text) = status_text {
        return Some(Message::StatusUpdate {
            service_name,
            status_text,
            health: health.unwrap_or(Health::Healthy),
        });
    }
    if let Some(reason) = stopping_reason {
        return Some(Message::Stopping {
            service_name,
            reason,
        });
    }
    if is_watchdog {
        return Some(Message::Watchdog { service_name });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_ready_matches_canonical_wire() {
        // ARRANGE
        let message = Message::Ready {
            service_name: "myservice",
            pid: 42,
        };
        let expected = b"SERVICE_NAME=myservice\nREADY=42";
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        // ACT
        let written = message.encode(&mut buf);

        // ASSERT
        let written = written.expect("buffer is large enough");
        assert_eq!(written, expected.len());
        assert_eq!(buf.get(..written), Some(expected.as_slice()));
    }

    #[test]
    fn encode_status_update_matches_canonical_wire() {
        // ARRANGE
        let cases = [
            (
                Message::StatusUpdate {
                    service_name: "myservice",
                    status_text: "All good",
                    health: Health::Healthy,
                },
                b"SERVICE_NAME=myservice\nSTATUS=All good\nHEALTH=healthy".as_slice(),
            ),
            (
                Message::StatusUpdate {
                    service_name: "myservice",
                    status_text: "Things are bad",
                    health: Health::Degraded,
                },
                b"SERVICE_NAME=myservice\nSTATUS=Things are bad\nHEALTH=degraded".as_slice(),
            ),
            (
                Message::StatusUpdate {
                    service_name: "myservice",
                    status_text: "Very bad",
                    health: Health::Unhealthy,
                },
                b"SERVICE_NAME=myservice\nSTATUS=Very bad\nHEALTH=unhealthy".as_slice(),
            ),
        ];
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        for (message, expected) in cases {
            // ACT
            let written = message.encode(&mut buf);

            // ASSERT
            let written = written.expect("buffer is large enough");
            assert_eq!(written, expected.len());
            assert_eq!(buf.get(..written), Some(expected));
        }
    }

    #[test]
    fn encode_stopping_matches_canonical_wire() {
        // ARRANGE
        let message = Message::Stopping {
            service_name: "myservice",
            reason: "Received SIGTERM",
        };
        let expected = b"SERVICE_NAME=myservice\nSTOPPING=Received SIGTERM";
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        // ACT
        let written = message.encode(&mut buf);

        // ASSERT
        let written = written.expect("buffer is large enough");
        assert_eq!(written, expected.len());
        assert_eq!(buf.get(..written), Some(expected.as_slice()));
    }

    #[test]
    fn encode_watchdog_matches_canonical_wire() {
        // ARRANGE
        let message = Message::Watchdog {
            service_name: "myservice",
        };
        let expected = b"SERVICE_NAME=myservice\nWATCHDOG=1";
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        // ACT
        let written = message.encode(&mut buf);

        // ASSERT
        let written = written.expect("buffer is large enough");
        assert_eq!(written, expected.len());
        assert_eq!(buf.get(..written), Some(expected.as_slice()));
    }

    #[test]
    fn decode_ready_from_canonical_wire() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nREADY=42";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(
            message,
            Some(Message::Ready {
                service_name: "myservice",
                pid: 42,
            })
        );
    }

    #[test]
    fn decode_status_update_from_canonical_wire() {
        // ARRANGE
        let cases = [
            (
                "SERVICE_NAME=myservice\nSTATUS=All good\nHEALTH=healthy",
                "All good",
                Health::Healthy,
            ),
            (
                "SERVICE_NAME=myservice\nSTATUS=Things are bad\nHEALTH=degraded",
                "Things are bad",
                Health::Degraded,
            ),
            (
                "SERVICE_NAME=myservice\nSTATUS=Very bad\nHEALTH=unhealthy",
                "Very bad",
                Health::Unhealthy,
            ),
        ];

        for (text, status_text, health) in cases {
            // ACT
            let message = decode(text);

            // ASSERT
            assert_eq!(
                message,
                Some(Message::StatusUpdate {
                    service_name: "myservice",
                    status_text,
                    health,
                })
            );
        }
    }

    #[test]
    fn decode_stopping_from_canonical_wire() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nSTOPPING=graceful shutdown";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(
            message,
            Some(Message::Stopping {
                service_name: "myservice",
                reason: "graceful shutdown",
            })
        );
    }

    #[test]
    fn decode_watchdog_from_canonical_wire() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nWATCHDOG=1";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(
            message,
            Some(Message::Watchdog {
                service_name: "myservice",
            })
        );
    }

    #[test]
    fn encode_decode_roundtrip() {
        // ARRANGE
        let messages = [
            Message::Ready {
                service_name: "myservice",
                pid: 42,
            },
            Message::StatusUpdate {
                service_name: "myservice",
                status_text: "Things are bad",
                health: Health::Degraded,
            },
            Message::Stopping {
                service_name: "myservice",
                reason: "graceful shutdown",
            },
            Message::Watchdog {
                service_name: "myservice",
            },
        ];
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        for message in messages {
            // ACT
            let written = message.encode(&mut buf).expect("buffer is large enough");
            let text = core::str::from_utf8(buf.get(..written).expect("written bytes in buffer"))
                .expect("canonical wire format is UTF-8");
            let decoded = decode(text);

            // ASSERT
            assert_eq!(decoded, Some(message));
        }
    }

    #[test]
    fn encode_returns_none_when_buffer_too_small() {
        // ARRANGE
        let message = Message::StatusUpdate {
            service_name: "myservice",
            status_text: "status",
            health: Health::Healthy,
        };
        let mut full = [0_u8; MAX_DATAGRAM_SIZE];
        let needed = message.encode(&mut full).expect("buffer is large enough");
        let mut exact = [0_u8; MAX_DATAGRAM_SIZE];
        let mut short = [0_u8; MAX_DATAGRAM_SIZE];
        let mut empty: [u8; 0] = [];
        let exact = exact
            .get_mut(..needed)
            .expect("needed fits the datagram size");
        let short = short
            .get_mut(..needed.saturating_sub(1))
            .expect("short slice fits the datagram size");

        // ACT
        let exact_written = message.encode(exact);
        let short_written = message.encode(short);
        let empty_written = message.encode(&mut empty);

        // ASSERT
        assert_eq!(exact_written, Some(needed));
        assert_eq!(short_written, None);
        assert_eq!(empty_written, None);
    }

    #[test]
    fn decode_rejects_invalid_ready_pid() {
        // ARRANGE
        let ready_only = "SERVICE_NAME=myservice\nREADY=not-a-number";
        let with_status = "SERVICE_NAME=myservice\nREADY=not-a-number\nSTATUS=recovering";

        // ACT
        let ready_result = decode(ready_only);
        let status_result = decode(with_status);

        // ASSERT
        assert_eq!(ready_result, None);
        assert_eq!(
            status_result,
            Some(Message::StatusUpdate {
                service_name: "myservice",
                status_text: "recovering",
                health: Health::Healthy,
            })
        );
    }

    #[test]
    fn decode_requires_service_name() {
        // ARRANGE
        let text = "READY=42";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(message, None);
    }

    #[test]
    fn decode_rejects_empty_text() {
        // ARRANGE
        let text = "";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(message, None);
    }

    #[test]
    fn decode_ignores_all_fields_without_service_name() {
        // ARRANGE
        let text = "READY=1\nSTATUS=msg\nHEALTH=degraded\nSTOPPING=reason\nWATCHDOG=1";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(message, None);
    }

    #[test]
    fn decode_prefers_ready_over_status() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nREADY=1\nSTATUS=Also present\nHEALTH=degraded";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(
            message,
            Some(Message::Ready {
                service_name: "myservice",
                pid: 1,
            })
        );
    }

    #[test]
    fn decode_prefers_status_over_stopping() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nSTATUS=Also present\nSTOPPING=reason";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(
            message,
            Some(Message::StatusUpdate {
                service_name: "myservice",
                status_text: "Also present",
                health: Health::Healthy,
            })
        );
    }

    #[test]
    fn decode_prefers_stopping_over_watchdog() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nSTOPPING=reason\nWATCHDOG=1";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(
            message,
            Some(Message::Stopping {
                service_name: "myservice",
                reason: "reason",
            })
        );
    }

    #[test]
    fn decode_status_without_health_defaults_to_healthy() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nSTATUS=Some status";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(
            message,
            Some(Message::StatusUpdate {
                service_name: "myservice",
                status_text: "Some status",
                health: Health::Healthy,
            })
        );
    }

    #[test]
    fn decode_status_with_invalid_health_defaults_to_healthy() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nSTATUS=Some status\nHEALTH=unknown";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(
            message,
            Some(Message::StatusUpdate {
                service_name: "myservice",
                status_text: "Some status",
                health: Health::Healthy,
            })
        );
    }

    #[test]
    fn decode_ignores_unknown_fields() {
        // ARRANGE
        let text = "FUTURE=value\nSERVICE_NAME=myservice\nOTHER=thing\nREADY=7\nTRAILING=field";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(
            message,
            Some(Message::Ready {
                service_name: "myservice",
                pid: 7,
            })
        );
    }

    #[test]
    fn decode_returns_none_for_metadata_without_message_body() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nHEALTH=degraded";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(message, None);
    }

    #[test]
    fn decode_duplicate_fields_last_value_wins() {
        // ARRANGE
        let text = "SERVICE_NAME=first\nSERVICE_NAME=second\nSTATUS=old\nSTATUS=new\nHEALTH=degraded\nHEALTH=unhealthy";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(
            message,
            Some(Message::StatusUpdate {
                service_name: "second",
                status_text: "new",
                health: Health::Unhealthy,
            })
        );
    }

    #[test]
    fn decode_invalid_ready_falls_through_to_watchdog() {
        // ARRANGE
        let text = "SERVICE_NAME=myservice\nREADY=bad\nWATCHDOG=1";

        // ACT
        let message = decode(text);

        // ASSERT
        assert_eq!(
            message,
            Some(Message::Watchdog {
                service_name: "myservice",
            })
        );
    }
}
