//! Shared rtnetlink connection creation, requests, and replies.

use futures_channel::mpsc::UnboundedReceiver;
use futures_util::StreamExt as _;
use net_sys_linux::error::NetSysError;
use netlink_linux::reply::Outcome;
use netlink_linux::{Message, Protocol};
use netlink_proto::sys::{SocketAddr, protocols};
use netlink_proto::{Connection, ConnectionHandle, Error};
use netlink_sys::{AsyncSocket as _, TokioSocket};
use netmodel::Name;
use rustix::io::Errno;

use crate::cache;
use crate::error::{Result, TokioError};

const RTNLGRP_LINK: u32 = 1;

/// Raw errno values reported when the targeted kernel object does not exist.
pub(crate) const ALREADY_ABSENT: &[i32] = &[
    Errno::NOENT.raw_os_error(),
    Errno::SRCH.raw_os_error(),
    Errno::ADDRNOTAVAIL.raw_os_error(),
    Errno::NODEV.raw_os_error(),
];

/// Raw errno values reported when the targeted kernel object already exists.
pub(crate) const ALREADY_PRESENT: &[i32] = &[Errno::EXIST.raw_os_error()];

// Raw errno values reported when the targeted link no longer exists.
const MISSING_LINK: &[i32] = &[Errno::NODEV.raw_os_error(), Errno::NOENT.raw_os_error()];

pub(crate) type Handle = ConnectionHandle<Protocol>;
pub(crate) type Messages = UnboundedReceiver<(Message, SocketAddr)>;

/// Multicast mask for the route netlink link notification group.
pub(crate) const fn link_membership() -> u32 {
    1 << (RTNLGRP_LINK - 1)
}

pub(crate) fn connect() -> Result<(Handle, Messages)> {
    let runtime = tokio::runtime::Handle::try_current().map_err(|_error| TokioError::NoRuntime)?;
    let (mut connection, handle, messages) = netlink_proto::new_connection_with_socket::<
        Protocol,
        TokioSocket,
    >(protocols::NETLINK_ROUTE)?;
    subscribe(&mut connection)?;
    runtime.spawn(connection);

    Ok((handle, messages))
}

pub(crate) async fn execute(handle: &Handle, message: Message) -> Result<()> {
    let mut responses = handle.request(message, kernel()).map_err(request_error)?;
    while let Some(message) = responses.next().await {
        if let Outcome::Reject(error) = netlink_linux::reply::classify(message) {
            return Err(TokioError::Io(error));
        }
    }

    Ok(())
}

pub(crate) async fn collect(handle: &Handle, message: Message) -> Result<Vec<Message>> {
    let mut responses = handle.request(message, kernel()).map_err(request_error)?;
    let mut replies = Vec::new();
    while let Some(message) = responses.next().await {
        match netlink_linux::reply::classify(message) {
            Outcome::Reject(error) => return Err(TokioError::Io(error)),
            Outcome::Reply(reply) => replies.push(reply),
            Outcome::Ack | Outcome::Other | Outcome::Overrun => {}
        }
    }

    Ok(replies)
}

pub(crate) async fn links(handle: &Handle) -> Result<Vec<netmodel::Link>> {
    let replies = collect(handle, netlink_linux::request::get_links()).await?;

    Ok(replies
        .iter()
        .filter_map(netlink_linux::parse::link)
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
pub(crate) fn is_missing(error: &std::io::Error) -> bool {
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

fn subscribe(connection: &mut Connection<Protocol, TokioSocket>) -> Result<()> {
    connection
        .socket_mut()
        .socket_mut()
        .bind(&SocketAddr::new(0, link_membership()))?;

    Ok(())
}

fn kernel() -> SocketAddr {
    SocketAddr::new(0, 0)
}

fn request_error(error: Error<Protocol>) -> std::io::Error {
    match error {
        Error::ConnectionClosed => {
            std::io::Error::new(std::io::ErrorKind::BrokenPipe, "netlink connection closed")
        }
        Error::NetlinkError(_message) => std::io::Error::other("netlink rejected the request"),
        Error::SocketIo(error) => error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn subscription_joins_the_link_group() {
        // ARRANGE
        let (mut connection, _handle, _messages) = netlink_proto::new_connection_with_socket::<
            Protocol,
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
        // ARRANGE
        let expected = TokioError::NoRuntime;

        // ACT
        let result = connect();

        // ASSERT
        assert_eq!(
            result.err().map(|error| error.to_string()),
            Some(expected.to_string())
        );
    }

    #[test]
    fn closed_connection_maps_to_broken_pipe() {
        // ARRANGE
        let error = Error::<Protocol>::ConnectionClosed;

        // ACT
        let error = request_error(error);

        // ASSERT
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
        assert_eq!(error.to_string(), "netlink connection closed");
    }

    #[test]
    fn absent_errnos_are_tolerated() {
        for code in [
            Errno::NOENT.raw_os_error(),
            Errno::SRCH.raw_os_error(),
            Errno::ADDRNOTAVAIL.raw_os_error(),
            Errno::NODEV.raw_os_error(),
        ] {
            // ARRANGE
            let error = TokioError::Io(std::io::Error::from_raw_os_error(code));

            // ACT
            let result = tolerate(Err(error), ALREADY_ABSENT);

            // ASSERT
            assert!(result.is_ok(), "errno {code} should be tolerated");
        }
    }

    #[test]
    fn present_errno_is_tolerated_only_by_the_present_set() {
        // ARRANGE
        let present_error = TokioError::Io(std::io::Error::from_raw_os_error(
            Errno::EXIST.raw_os_error(),
        ));
        let absent_error = TokioError::Io(std::io::Error::from_raw_os_error(
            Errno::EXIST.raw_os_error(),
        ));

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
        let error = TokioError::Io(std::io::Error::from_raw_os_error(
            Errno::PERM.raw_os_error(),
        ));

        // ACT
        let result = tolerate(Err(error), ALREADY_ABSENT);

        // ASSERT
        assert!(matches!(
            result,
            Err(TokioError::Io(error)) if error.raw_os_error() == Some(Errno::PERM.raw_os_error())
        ));
    }

    #[test]
    fn error_without_raw_errno_is_propagated() {
        // ARRANGE
        let error = TokioError::Io(std::io::Error::from(std::io::ErrorKind::Other));

        // ACT
        let result = tolerate(Err(error), ALREADY_ABSENT);

        // ASSERT
        assert!(result.is_err());
    }
}
