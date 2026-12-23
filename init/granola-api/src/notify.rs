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
    ///
    /// Returns the number of bytes written, or `None` when `buf` is too small.
    /// On `None` the buffer may contain partially written bytes, so callers must
    /// not send the buffer.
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
///
/// Unknown fields are ignored. A `SERVICE_NAME` field must be present (an empty
/// value is accepted), and messages carrying several recognized fields prefer
/// `READY`, then `STATUS`, then `STOPPING`, then `WATCHDOG`. `WATCHDOG=1`
/// decodes to `Message::Watchdog`.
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
