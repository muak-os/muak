//! Uevent parsing over a netlink socket, borrowing fields from an internal buffer.

use std::os::fd::OwnedFd;

use anyhow::{Context as _, Result};
use rustix::net::netlink::{KOBJECT_UEVENT, SocketAddrNetlink};
use rustix::net::{AddressFamily, RecvFlags, SocketFlags, SocketType, bind, recv, socket_with};

const KOBJECT_GROUP: u32 = 1;

const MAX_SIZE: usize = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action<'a> {
    Add,
    Remove,
    Other(&'a str),
}

#[derive(Debug)]
pub(crate) struct Uevent<'a> {
    pub action: Action<'a>,
    pub modalias: Option<&'a str>,
    pub subsystem: Option<&'a str>,
}

pub(crate) struct Listener {
    socket: OwnedFd,
    buf: [u8; MAX_SIZE],
}

impl Listener {
    pub(crate) fn new() -> Result<Self> {
        let socket = socket_with(
            AddressFamily::NETLINK,
            SocketType::DGRAM,
            SocketFlags::CLOEXEC,
            Some(KOBJECT_UEVENT),
        )
        .context("Failed to create netlink socket")?;

        let addr = SocketAddrNetlink::new(0, KOBJECT_GROUP);
        bind(&socket, &addr).context("Failed to bind netlink socket")?;

        Ok(Self {
            socket,
            buf: [0_u8; MAX_SIZE],
        })
    }

    /// Reads the next uevent from the netlink socket.
    pub(crate) fn recv(&mut self) -> Result<Uevent<'_>> {
        let (bytes_initialized, _total_bytes) =
            recv(&self.socket, &mut self.buf[..], RecvFlags::empty())
                .context("Failed to receive uevent")?;

        let data = self.buf.get(..bytes_initialized).unwrap_or_default();

        Ok(parse(data))
    }
}

fn parse(data: &[u8]) -> Uevent<'_> {
    let mut parts = data.split(|&byte| byte == 0).filter_map(|part| {
        core::str::from_utf8(part)
            .ok()
            .filter(|text| !text.is_empty())
    });

    let Some(header) = parts.next() else {
        return Uevent {
            action: Action::Other(""),
            modalias: None,
            subsystem: None,
        };
    };

    let action = header
        .split_once('@')
        .map_or(Action::Other(header), |(act, _)| parse_action(act));

    if !matches!(action, Action::Add) {
        return Uevent {
            action,
            modalias: None,
            subsystem: None,
        };
    }

    let mut event = Uevent {
        action,
        modalias: None,
        subsystem: None,
    };
    (event.modalias, event.subsystem) = scan_keys(parts);
    event
}

fn scan_keys<'a>(parts: impl Iterator<Item = &'a str>) -> (Option<&'a str>, Option<&'a str>) {
    let mut modalias = None;
    let mut subsystem = None;

    for text in parts {
        let Some((key, value)) = text.split_once('=') else {
            continue;
        };
        match key {
            "MODALIAS" => modalias = Some(value),
            "SUBSYSTEM" => subsystem = Some(value),
            _ => {}
        }
    }

    (modalias, subsystem)
}

fn parse_action(act: &str) -> Action<'_> {
    match act {
        "add" => Action::Add,
        "remove" => Action::Remove,
        other => Action::Other(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_add_with_modalias() {
        // ARRANGE
        let data = b"add@/devices/pci0000:00/0000:00:1f.6\0ACTION=add\0DEVPATH=/devices/pci0000:00/0000:00:1f.6\0SUBSYSTEM=pci\0MODALIAS=pci:v00008086d00001234\0";

        // ACT
        let event = parse(data);

        // ASSERT
        assert_eq!(event.action, Action::Add);
        assert_eq!(event.modalias, Some("pci:v00008086d00001234"));
        assert_eq!(event.subsystem, Some("pci"));
    }

    #[test]
    fn parse_remove() {
        // ARRANGE
        let data = b"remove@/devices/usb/1-1\0ACTION=remove\0SUBSYSTEM=usb\0";

        // ACT
        let event = parse(data);

        // ASSERT
        assert_eq!(event.action, Action::Remove);
        assert_eq!(event.modalias, None);
    }

    #[test]
    fn parse_no_modalias() {
        // ARRANGE
        let data = b"add@/devices/virtual/net/lo\0ACTION=add\0SUBSYSTEM=net\0";

        // ACT
        let event = parse(data);

        // ASSERT
        assert_eq!(event.action, Action::Add);
        assert_eq!(event.modalias, None);
    }

    #[test]
    fn parse_unknown_action() {
        // ARRANGE
        let data = b"change@/devices/usb/1-1\0ACTION=change\0MODALIAS=usb:v046D\0";

        // ACT
        let event = parse(data);

        // ASSERT
        assert_eq!(event.action, Action::Other("change"));
        assert_eq!(event.modalias, None);
    }

    #[test]
    fn parse_empty_message() {
        // ACT
        let event = parse(b"");

        // ASSERT
        assert_eq!(event.action, Action::Other(""));
        assert_eq!(event.modalias, None);
        assert_eq!(event.subsystem, None);
    }
}
