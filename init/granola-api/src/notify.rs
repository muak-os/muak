//! Shared notify wire protocol between services and the supervisor.

use core::error::Error;
use core::fmt::{self, Write as _};

use crate::Health;

/// Maximum size of a notify datagram in bytes.
pub const MAX_DATAGRAM_SIZE: usize = 4096;

/// Borrowed notify message exchanged over the supervisor socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Message<'a> {
    /// Name of the notifying service.
    pub service_name: &'a str,
    /// Message body and its fields.
    pub kind: Kind<'a>,
}

/// Body of a notify message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind<'a> {
    /// Service finished initialization and is ready to serve.
    Ready {
        /// Process identifier claimed by the service.
        pid: u32,
    },
    /// Service reports a status update and its current health.
    StatusUpdate {
        /// Human readable status text.
        status_text: &'a str,
        /// Health reported alongside the status text.
        health: Health,
    },
    /// Service is shutting down.
    Stopping {
        /// Reason for the shutdown.
        reason: &'a str,
    },
    /// Service watchdog keepalive.
    Watchdog,
}

impl<'a> Message<'a> {
    /// Encodes this message into `buf` using the canonical wire format.
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError::BufferTooSmall`] when `buf` cannot hold the message.
    pub fn encode(&self, buf: &mut [u8]) -> Result<usize, EncodeError> {
        let mut writer = Writer::new(buf);
        let service_name = self.service_name;
        let result = match self.kind {
            Kind::Ready { pid } => write!(writer, "SERVICE_NAME={service_name}\nREADY={pid}"),
            Kind::StatusUpdate {
                status_text,
                health,
            } => write!(
                writer,
                "SERVICE_NAME={service_name}\nSTATUS={status_text}\nHEALTH={}",
                health.as_str()
            ),
            Kind::Stopping { reason } => {
                write!(writer, "SERVICE_NAME={service_name}\nSTOPPING={reason}")
            }
            Kind::Watchdog => write!(writer, "SERVICE_NAME={service_name}\nWATCHDOG=1"),
        };
        result.map_err(|_error| EncodeError::BufferTooSmall)?;
        Ok(writer.len)
    }

    /// Decodes a borrowed notify message from a datagram payload.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError::InvalidUtf8`] when the payload is not UTF-8,
    /// [`DecodeError::MissingServiceName`] when `SERVICE_NAME` is absent, and
    /// [`DecodeError::MissingMessage`] when no recognized body is present.
    pub fn decode(buf: &'a [u8]) -> Result<Self, DecodeError> {
        let text = core::str::from_utf8(buf).map_err(|_error| DecodeError::InvalidUtf8)?;
        let mut fields = Fields::new();
        for line in text.lines() {
            fields.accept(line);
        }
        fields.into_message()
    }
}

/// Error returned when a notify message cannot be encoded into a buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodeError {
    /// The destination buffer is smaller than the encoded message.
    BufferTooSmall,
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::BufferTooSmall => f.write_str("notify buffer is too small"),
        }
    }
}

impl Error for EncodeError {}

/// Error returned when a notify datagram payload cannot be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// The payload is not valid UTF-8.
    InvalidUtf8,
    /// The payload has no `SERVICE_NAME` field.
    MissingServiceName,
    /// The payload has no recognized message body.
    MissingMessage,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidUtf8 => f.write_str("notify payload is not valid UTF-8"),
            Self::MissingServiceName => f.write_str("notify payload is missing SERVICE_NAME"),
            Self::MissingMessage => f.write_str("notify payload has no recognized message body"),
        }
    }
}

impl Error for DecodeError {}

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

struct Fields<'a> {
    service_name: Option<&'a str>,
    ready_pid: Option<u32>,
    status_text: Option<&'a str>,
    health: Option<Health>,
    stopping_reason: Option<&'a str>,
    is_watchdog: bool,
}

impl<'a> Fields<'a> {
    const fn new() -> Self {
        Self {
            service_name: None,
            ready_pid: None,
            status_text: None,
            health: None,
            stopping_reason: None,
            is_watchdog: false,
        }
    }

    fn accept(&mut self, line: &'a str) {
        match line.split_once('=') {
            Some(("SERVICE_NAME", name)) => self.service_name = Some(name),
            Some(("READY", pid_text)) => self.ready_pid = pid_text.parse().ok(),
            Some(("STATUS", status)) => self.status_text = Some(status),
            Some(("HEALTH", health_text)) => self.health = health_text.parse().ok(),
            Some(("STOPPING", reason)) => self.stopping_reason = Some(reason),
            Some(("WATCHDOG", "1")) => self.is_watchdog = true,
            _ => {}
        }
    }

    fn into_message(self) -> Result<Message<'a>, DecodeError> {
        let service_name = self.service_name.ok_or(DecodeError::MissingServiceName)?;

        if let Some(pid) = self.ready_pid {
            return Ok(Message {
                service_name,
                kind: Kind::Ready { pid },
            });
        }
        if let Some(status_text) = self.status_text {
            return Ok(Message {
                service_name,
                kind: Kind::StatusUpdate {
                    status_text,
                    health: self.health.unwrap_or(Health::Healthy),
                },
            });
        }
        if let Some(reason) = self.stopping_reason {
            return Ok(Message {
                service_name,
                kind: Kind::Stopping { reason },
            });
        }
        if self.is_watchdog {
            return Ok(Message {
                service_name,
                kind: Kind::Watchdog,
            });
        }
        Err(DecodeError::MissingMessage)
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString as _;

    use super::*;

    #[test]
    fn encode_ready_matches_canonical_wire() {
        // ARRANGE
        let message = Message {
            service_name: "myservice",
            kind: Kind::Ready { pid: 42 },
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
                Message {
                    service_name: "myservice",
                    kind: Kind::StatusUpdate {
                        status_text: "All good",
                        health: Health::Healthy,
                    },
                },
                b"SERVICE_NAME=myservice\nSTATUS=All good\nHEALTH=healthy".as_slice(),
            ),
            (
                Message {
                    service_name: "myservice",
                    kind: Kind::StatusUpdate {
                        status_text: "Things are bad",
                        health: Health::Degraded,
                    },
                },
                b"SERVICE_NAME=myservice\nSTATUS=Things are bad\nHEALTH=degraded".as_slice(),
            ),
            (
                Message {
                    service_name: "myservice",
                    kind: Kind::StatusUpdate {
                        status_text: "Very bad",
                        health: Health::Unhealthy,
                    },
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
        let message = Message {
            service_name: "myservice",
            kind: Kind::Stopping {
                reason: "Received SIGTERM",
            },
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
        let message = Message {
            service_name: "myservice",
            kind: Kind::Watchdog,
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
        let text = b"SERVICE_NAME=myservice\nREADY=42";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(
            message,
            Ok(Message {
                service_name: "myservice",
                kind: Kind::Ready { pid: 42 },
            })
        );
    }

    #[test]
    fn decode_status_update_from_canonical_wire() {
        // ARRANGE
        let cases = [
            (
                b"SERVICE_NAME=myservice\nSTATUS=All good\nHEALTH=healthy".as_slice(),
                "All good",
                Health::Healthy,
            ),
            (
                b"SERVICE_NAME=myservice\nSTATUS=Things are bad\nHEALTH=degraded".as_slice(),
                "Things are bad",
                Health::Degraded,
            ),
            (
                b"SERVICE_NAME=myservice\nSTATUS=Very bad\nHEALTH=unhealthy".as_slice(),
                "Very bad",
                Health::Unhealthy,
            ),
        ];

        for (text, status_text, health) in cases {
            // ACT
            let message = Message::decode(text);

            // ASSERT
            assert_eq!(
                message,
                Ok(Message {
                    service_name: "myservice",
                    kind: Kind::StatusUpdate {
                        status_text,
                        health,
                    },
                })
            );
        }
    }

    #[test]
    fn decode_stopping_from_canonical_wire() {
        // ARRANGE
        let text = b"SERVICE_NAME=myservice\nSTOPPING=graceful shutdown";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(
            message,
            Ok(Message {
                service_name: "myservice",
                kind: Kind::Stopping {
                    reason: "graceful shutdown",
                },
            })
        );
    }

    #[test]
    fn decode_watchdog_from_canonical_wire() {
        // ARRANGE
        let text = b"SERVICE_NAME=myservice\nWATCHDOG=1";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(
            message,
            Ok(Message {
                service_name: "myservice",
                kind: Kind::Watchdog,
            })
        );
    }

    #[test]
    fn encode_decode_roundtrip() {
        // ARRANGE
        let messages = [
            Message {
                service_name: "myservice",
                kind: Kind::Ready { pid: 42 },
            },
            Message {
                service_name: "myservice",
                kind: Kind::StatusUpdate {
                    status_text: "Things are bad",
                    health: Health::Degraded,
                },
            },
            Message {
                service_name: "myservice",
                kind: Kind::Stopping {
                    reason: "graceful shutdown",
                },
            },
            Message {
                service_name: "myservice",
                kind: Kind::Watchdog,
            },
        ];
        let mut buf = [0_u8; MAX_DATAGRAM_SIZE];

        for message in messages {
            // ACT
            let written = message.encode(&mut buf).expect("buffer is large enough");
            let bytes = buf.get(..written).expect("written bytes in buffer");
            let decoded = Message::decode(bytes);

            // ASSERT
            assert_eq!(decoded, Ok(message));
        }
    }

    #[test]
    fn encode_returns_buffer_too_small_when_buffer_is_short() {
        // ARRANGE
        let message = Message {
            service_name: "myservice",
            kind: Kind::StatusUpdate {
                status_text: "status",
                health: Health::Healthy,
            },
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
        assert_eq!(exact_written, Ok(needed));
        assert_eq!(short_written, Err(EncodeError::BufferTooSmall));
        assert_eq!(empty_written, Err(EncodeError::BufferTooSmall));
    }

    #[test]
    fn decode_rejects_invalid_utf8() {
        // ARRANGE
        let bytes = [0xff_u8, 0xfe];

        // ACT
        let message = Message::decode(&bytes);

        // ASSERT
        assert_eq!(message, Err(DecodeError::InvalidUtf8));
    }

    #[test]
    fn decode_rejects_invalid_ready_pid() {
        // ARRANGE
        let ready_only = b"SERVICE_NAME=myservice\nREADY=not-a-number";
        let with_status = b"SERVICE_NAME=myservice\nREADY=not-a-number\nSTATUS=recovering";

        // ACT
        let ready_result = Message::decode(ready_only);
        let status_result = Message::decode(with_status);

        // ASSERT
        assert_eq!(ready_result, Err(DecodeError::MissingMessage));
        assert_eq!(
            status_result,
            Ok(Message {
                service_name: "myservice",
                kind: Kind::StatusUpdate {
                    status_text: "recovering",
                    health: Health::Healthy,
                },
            })
        );
    }

    #[test]
    fn decode_requires_service_name() {
        // ARRANGE
        let text = b"READY=42";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(message, Err(DecodeError::MissingServiceName));
    }

    #[test]
    fn decode_rejects_empty_text() {
        // ARRANGE
        let text = b"";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(message, Err(DecodeError::MissingServiceName));
    }

    #[test]
    fn decode_ignores_all_fields_without_service_name() {
        // ARRANGE
        let text = b"READY=1\nSTATUS=msg\nHEALTH=degraded\nSTOPPING=reason\nWATCHDOG=1";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(message, Err(DecodeError::MissingServiceName));
    }

    #[test]
    fn decode_prefers_ready_over_status() {
        // ARRANGE
        let text = b"SERVICE_NAME=myservice\nREADY=1\nSTATUS=Also present\nHEALTH=degraded";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(
            message,
            Ok(Message {
                service_name: "myservice",
                kind: Kind::Ready { pid: 1 },
            })
        );
    }

    #[test]
    fn decode_prefers_status_over_stopping() {
        // ARRANGE
        let text = b"SERVICE_NAME=myservice\nSTATUS=Also present\nSTOPPING=reason";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(
            message,
            Ok(Message {
                service_name: "myservice",
                kind: Kind::StatusUpdate {
                    status_text: "Also present",
                    health: Health::Healthy,
                },
            })
        );
    }

    #[test]
    fn decode_prefers_stopping_over_watchdog() {
        // ARRANGE
        let text = b"SERVICE_NAME=myservice\nSTOPPING=reason\nWATCHDOG=1";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(
            message,
            Ok(Message {
                service_name: "myservice",
                kind: Kind::Stopping { reason: "reason" },
            })
        );
    }

    #[test]
    fn decode_status_without_health_defaults_to_healthy() {
        // ARRANGE
        let text = b"SERVICE_NAME=myservice\nSTATUS=Some status";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(
            message,
            Ok(Message {
                service_name: "myservice",
                kind: Kind::StatusUpdate {
                    status_text: "Some status",
                    health: Health::Healthy,
                },
            })
        );
    }

    #[test]
    fn decode_status_with_invalid_health_defaults_to_healthy() {
        // ARRANGE
        let text = b"SERVICE_NAME=myservice\nSTATUS=Some status\nHEALTH=unknown";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(
            message,
            Ok(Message {
                service_name: "myservice",
                kind: Kind::StatusUpdate {
                    status_text: "Some status",
                    health: Health::Healthy,
                },
            })
        );
    }

    #[test]
    fn decode_ignores_unknown_fields() {
        // ARRANGE
        let text = b"FUTURE=value\nSERVICE_NAME=myservice\nOTHER=thing\nREADY=7\nTRAILING=field";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(
            message,
            Ok(Message {
                service_name: "myservice",
                kind: Kind::Ready { pid: 7 },
            })
        );
    }

    #[test]
    fn decode_rejects_metadata_without_message_body() {
        // ARRANGE
        let text = b"SERVICE_NAME=myservice\nHEALTH=degraded";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(message, Err(DecodeError::MissingMessage));
    }

    #[test]
    fn decode_duplicate_fields_last_value_wins() {
        // ARRANGE
        let text = b"SERVICE_NAME=first\nSERVICE_NAME=second\nSTATUS=old\nSTATUS=new\nHEALTH=degraded\nHEALTH=unhealthy";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(
            message,
            Ok(Message {
                service_name: "second",
                kind: Kind::StatusUpdate {
                    status_text: "new",
                    health: Health::Unhealthy,
                },
            })
        );
    }

    #[test]
    fn decode_invalid_ready_falls_through_to_watchdog() {
        // ARRANGE
        let text = b"SERVICE_NAME=myservice\nREADY=bad\nWATCHDOG=1";

        // ACT
        let message = Message::decode(text);

        // ASSERT
        assert_eq!(
            message,
            Ok(Message {
                service_name: "myservice",
                kind: Kind::Watchdog,
            })
        );
    }

    #[test]
    fn encode_error_display_and_error_trait() {
        // ARRANGE
        let error = EncodeError::BufferTooSmall;

        // ACT
        let rendered = error.to_string();
        let as_error: &dyn Error = &error;

        // ASSERT
        assert_eq!(rendered, "notify buffer is too small");
        assert_eq!(as_error.to_string(), "notify buffer is too small");
    }

    #[test]
    fn decode_error_display_and_error_trait() {
        // ARRANGE
        let cases = [
            (
                DecodeError::InvalidUtf8,
                "notify payload is not valid UTF-8",
            ),
            (
                DecodeError::MissingServiceName,
                "notify payload is missing SERVICE_NAME",
            ),
            (
                DecodeError::MissingMessage,
                "notify payload has no recognized message body",
            ),
        ];

        // ACT & ASSERT
        for (error, expected) in cases {
            let as_error: &dyn Error = &error;
            assert_eq!(error.to_string(), expected);
            assert_eq!(as_error.to_string(), expected);
        }
    }
}
