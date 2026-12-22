//! Shared rtnetlink connection creation, requests, and replies.

use std::io;

use futures_channel::mpsc::UnboundedReceiver;
use futures_util::StreamExt as _;
use net_sys_linux::error::NetSysError;
use netlink_linux::Message;
use netlink_packet_core::{ErrorMessage, NetlinkMessage, NetlinkPayload};
use netlink_packet_route::RouteNetlinkMessage;
use netlink_proto::sys::{SocketAddr, protocols};
use netlink_proto::{Connection, ConnectionHandle, Error};
use netlink_sys::{AsyncSocket as _, TokioSocket};
use netmodel::Name;

use crate::cache;
use crate::error::{Result, TokioError};

const RTNLGRP_LINK: u32 = 1;

/// Raw errno values reported when the targeted kernel object does not exist.
pub(crate) const ALREADY_ABSENT: &[i32] =
    &[libc::ENOENT, libc::ESRCH, libc::EADDRNOTAVAIL, libc::ENODEV];

/// Raw errno values reported when the targeted kernel object already exists.
pub(crate) const ALREADY_PRESENT: &[i32] = &[libc::EEXIST];

// Raw errno values reported when the targeted link no longer exists.
const MISSING_LINK: &[i32] = &[libc::ENODEV, libc::ENOENT];

pub(crate) type Handle = ConnectionHandle<RouteNetlinkMessage>;
pub(crate) type Messages = UnboundedReceiver<(NetlinkMessage<RouteNetlinkMessage>, SocketAddr)>;

/// Multicast mask for the route netlink link notification group.
pub(crate) const fn link_membership() -> u32 {
    1 << (RTNLGRP_LINK - 1)
}

pub(crate) fn connect() -> Result<(Handle, Messages)> {
    let runtime = tokio::runtime::Handle::try_current().map_err(|_error| TokioError::NoRuntime)?;
    let (mut connection, handle, messages) = netlink_proto::new_connection_with_socket::<
        RouteNetlinkMessage,
        TokioSocket,
    >(protocols::NETLINK_ROUTE)?;
    subscribe(&mut connection)?;
    runtime.spawn(connection);

    Ok((handle, messages))
}

pub(crate) async fn execute(handle: &Handle, message: Message) -> Result<()> {
    let mut responses = handle.request(message, kernel()).map_err(request_error)?;
    while let Some(message) = responses.next().await {
        check(message.payload)?;
    }

    Ok(())
}

pub(crate) async fn collect(handle: &Handle, message: Message) -> Result<Vec<RouteNetlinkMessage>> {
    let mut responses = handle.request(message, kernel()).map_err(request_error)?;
    let mut replies = Vec::new();
    while let Some(message) = responses.next().await {
        if let NetlinkPayload::Error(error) = message.payload {
            reject(&error)?;
            continue;
        }
        if let NetlinkPayload::InnerMessage(inner) = message.payload {
            replies.push(inner);
        }
    }

    Ok(replies)
}

pub(crate) async fn links(handle: &Handle) -> Result<Vec<netmodel::Link>> {
    let replies = collect(handle, netlink_linux::get_links()).await?;

    Ok(replies
        .iter()
        .filter_map(netlink_linux::parse_link)
        .collect())
}

/// Forgets the cached index of `name` and reports `NotFound` when `result` says the link no longer exists.
pub(crate) async fn forget_absent(
    indices: &cache::Index,
    name: &Name,
    result: Result<()>,
) -> Result<()> {
    match result {
        Err(TokioError::Io(error)) if is_missing(&error) => {
            indices.forget(name).await;
            Err(NetSysError::NotFound(*name).into())
        }
        other => other,
    }
}

/// Returns whether `error` reports that the targeted link no longer exists.
pub(crate) fn is_missing(error: &io::Error) -> bool {
    error
        .raw_os_error()
        .is_some_and(|code| MISSING_LINK.contains(&code))
}

/// Accepts the listed raw errno values as a successful no-op outcome.
pub(crate) fn tolerate(result: Result<()>, errnos: &[i32]) -> Result<()> {
    match result {
        Err(TokioError::Io(error))
            if error
                .raw_os_error()
                .is_some_and(|code| errnos.contains(&code)) =>
        {
            Ok(())
        }
        other => other,
    }
}

fn subscribe(connection: &mut Connection<RouteNetlinkMessage, TokioSocket>) -> Result<()> {
    connection
        .socket_mut()
        .socket_mut()
        .bind(&SocketAddr::new(0, link_membership()))?;

    Ok(())
}

fn kernel() -> SocketAddr {
    SocketAddr::new(0, 0)
}

fn check(payload: NetlinkPayload<RouteNetlinkMessage>) -> Result<()> {
    let NetlinkPayload::Error(error) = payload else {
        return Ok(());
    };

    reject(&error)
}

fn reject(error: &ErrorMessage) -> Result<()> {
    if error.code.is_some() {
        return Err(TokioError::Io(error.to_io()));
    }

    Ok(())
}

fn request_error(error: Error<RouteNetlinkMessage>) -> io::Error {
    match error {
        Error::ConnectionClosed => {
            io::Error::new(io::ErrorKind::BrokenPipe, "netlink connection closed")
        }
        Error::NetlinkError(_message) => io::Error::other("netlink rejected the request"),
        Error::SocketIo(error) => error,
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroI32;

    use netlink_packet_core::{ErrorBuffer, Parseable as _};

    use super::*;

    fn nack(code: i32) -> ErrorMessage {
        let bytes = code.to_le_bytes();
        let buffer = ErrorBuffer::new_checked(&bytes).expect("error buffer");

        ErrorMessage::parse(&buffer).expect("parsed error message")
    }

    #[tokio::test]
    async fn subscription_joins_the_link_group() {
        // ARRANGE
        let (mut connection, _handle, _messages) = netlink_proto::new_connection_with_socket::<
            RouteNetlinkMessage,
            TokioSocket,
        >(protocols::NETLINK_ROUTE)
        .expect("netlink connection");

        // ACT
        let result = subscribe(&mut connection);
        let mut address = SocketAddr::new(0, 0);
        connection
            .socket_mut()
            .socket_mut()
            .get_address(&mut address)
            .expect("bound socket address");

        // ASSERT
        assert_eq!(link_membership(), 1);
        result.expect("link subscription binds");
        assert_eq!(address.multicast_groups(), link_membership());
    }

    #[test]
    fn connect_requires_a_running_runtime() {
        // ARRANGE & ACT
        let result = connect();

        // ASSERT
        assert!(matches!(result, Err(TokioError::NoRuntime)));
    }

    #[test]
    fn acknowledgment_is_success() {
        // ARRANGE
        let payload = NetlinkPayload::Error(ErrorMessage::default());

        // ACT
        let result = check(payload);

        // ASSERT
        result.expect("acknowledgment is accepted");
    }

    #[test]
    fn absent_errnos_are_tolerated() {
        for code in [libc::ENOENT, libc::ESRCH, libc::EADDRNOTAVAIL, libc::ENODEV] {
            // ARRANGE
            let error = TokioError::Io(io::Error::from_raw_os_error(code));

            // ACT
            let result = tolerate(Err(error), ALREADY_ABSENT);

            // ASSERT
            assert!(result.is_ok(), "errno {code} should be tolerated");
        }
    }

    #[test]
    fn kernel_nack_errno_reaches_the_absent_set() {
        for code in [libc::ESRCH, libc::ENODEV] {
            // ARRANGE
            let payload = NetlinkPayload::Error(nack(-code));

            // ACT
            let result = tolerate(check(payload), ALREADY_ABSENT);

            // ASSERT
            assert!(result.is_ok(), "errno {code} should be tolerated");
        }
    }

    #[test]
    fn present_errno_is_tolerated_only_by_the_present_set() {
        // ARRANGE
        let present_error = TokioError::Io(io::Error::from_raw_os_error(libc::EEXIST));
        let absent_error = TokioError::Io(io::Error::from_raw_os_error(libc::EEXIST));

        // ACT
        let present = tolerate(Err(present_error), ALREADY_PRESENT);
        let absent = tolerate(Err(absent_error), ALREADY_ABSENT);

        // ASSERT
        present.expect("EEXIST is tolerated by the present set");
        assert!(
            matches!(absent, Err(TokioError::Io(_))),
            "EEXIST is rejected by the absent set"
        );
    }

    #[test]
    fn unrelated_errno_is_propagated() {
        // ARRANGE
        let error = TokioError::Io(io::Error::from_raw_os_error(libc::EPERM));

        // ACT
        let result = tolerate(Err(error), ALREADY_ABSENT);

        // ASSERT
        assert!(matches!(
            result,
            Err(TokioError::Io(error)) if error.raw_os_error() == Some(libc::EPERM)
        ));
    }

    #[test]
    fn error_without_raw_errno_is_propagated() {
        // ARRANGE
        let error = TokioError::Io(io::Error::from(io::ErrorKind::Other));

        // ACT
        let result = tolerate(Err(error), ALREADY_ABSENT);

        // ASSERT
        assert!(result.is_err());
    }

    #[test]
    fn kernel_rejection_becomes_an_io_error() {
        // ARRANGE
        let code = NonZeroI32::new(17_i32).expect("nonzero errno");
        let payload = NetlinkPayload::Error(nack(-code.get()));

        // ACT
        let result = check(payload);

        // ASSERT
        assert!(matches!(
            result,
            Err(TokioError::Io(error)) if error.kind() == io::ErrorKind::AlreadyExists
        ));
    }
}
