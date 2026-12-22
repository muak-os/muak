//! Unsolicited rtnetlink notifications mapped to domain link events.

use std::collections::HashMap;
use std::io;

use futures_util::StreamExt as _;
use netlink_packet_core::NetlinkPayload;
use netlink_packet_route::RouteNetlinkMessage;
use netmodel::{LinkEvent, LinkId, LinkState};
use tokio::sync::Mutex;

use crate::control::{self, Messages};
use crate::error::{Result, TokioError};

pub(crate) struct Events {
    state: Mutex<State>,
}

struct State {
    messages: Messages,
    handle: control::Handle,
    previous: HashMap<LinkId, LinkState>,
    seeded: bool,
}

impl Events {
    pub(crate) fn new(messages: Messages, handle: control::Handle) -> Self {
        Self {
            state: Mutex::new(State {
                messages,
                handle,
                previous: HashMap::new(),
                seeded: false,
            }),
        }
    }

    pub(crate) async fn next(&self) -> Result<LinkEvent> {
        drain(&self.state).await
    }
}

impl net_runtime::Events for super::Tokio {
    async fn next(&self) -> net_runtime::error::Result<LinkEvent> {
        let event = self.events.next().await?;
        self.indices.forget_event(&event).await;

        Ok(event)
    }
}

async fn drain(state: &Mutex<State>) -> Result<LinkEvent> {
    let mut state = state.lock().await;
    seed(&mut state).await;

    loop {
        if let Some(event) = step(&mut state).await? {
            return Ok(event);
        }
    }
}

async fn seed(state: &mut State) {
    if state.seeded {
        return;
    }

    state.seeded = true;
    let Ok(links) = control::links(&state.handle).await else {
        return;
    };

    state.previous = links
        .into_iter()
        .map(|link| (link.id, link.state()))
        .collect();
}

async fn step(state: &mut State) -> Result<Option<LinkEvent>> {
    let payload = state
        .messages
        .next()
        .await
        .map(|(message, _source)| message.payload);

    classify_stream(payload, &mut state.previous)
}

fn classify_stream(
    payload: Option<NetlinkPayload<RouteNetlinkMessage>>,
    previous: &mut HashMap<LinkId, LinkState>,
) -> Result<Option<LinkEvent>> {
    match payload {
        Some(payload) => classify(payload, previous),
        None => Err(TokioError::Io(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "netlink event stream closed",
        ))),
    }
}

fn classify(
    payload: NetlinkPayload<RouteNetlinkMessage>,
    previous: &mut HashMap<LinkId, LinkState>,
) -> Result<Option<LinkEvent>> {
    if let NetlinkPayload::Error(error) = payload {
        return match error.code {
            Some(_) => Err(TokioError::Io(error.to_io())),
            None => Ok(None),
        };
    }
    if let NetlinkPayload::Overrun(_) = payload {
        return Err(TokioError::Io(io::Error::other(
            "netlink event buffer overran, events may be lost",
        )));
    }
    if let NetlinkPayload::InnerMessage(message) = payload {
        return Ok(classify_inner(&message, previous));
    }

    Ok(None)
}

fn classify_inner(
    message: &RouteNetlinkMessage,
    previous: &mut HashMap<LinkId, LinkState>,
) -> Option<LinkEvent> {
    if let RouteNetlinkMessage::DelLink(ref reply) = *message {
        previous.remove(&LinkId::new(reply.header.index));
    }

    let state = netlink_linux::parse_link(message).map(|link| (link.id, link.state()));
    let known = state.and_then(|(id, _)| previous.get(&id).copied());
    let event = netlink_linux::parse_event(message, known);

    if let Some((id, link_state)) = state {
        previous.insert(id, link_state);
    }

    event
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroI32;

    use netlink_packet_core::{ErrorBuffer, ErrorMessage, Parseable as _};

    use super::*;

    fn nack(code: i32) -> ErrorMessage {
        let bytes = code.to_le_bytes();
        let buffer = ErrorBuffer::new_checked(&bytes).expect("error buffer");

        ErrorMessage::parse(&buffer).expect("parsed error message")
    }

    #[test]
    fn closed_stream_is_reported_as_an_error() {
        // ARRANGE
        let mut previous = HashMap::new();

        // ACT
        let result = classify_stream(None, &mut previous);

        // ASSERT
        assert!(matches!(
            result,
            Err(TokioError::Io(error))
                if error.kind() == io::ErrorKind::BrokenPipe
                    && error.to_string() == "netlink event stream closed"
        ));
    }

    #[test]
    fn overrun_is_reported_as_an_error() {
        // ARRANGE
        let mut previous = HashMap::new();

        // ACT
        let result = classify(NetlinkPayload::Overrun(Vec::new()), &mut previous);

        // ASSERT
        assert!(matches!(
            result,
            Err(TokioError::Io(error))
                if error.to_string() == "netlink event buffer overran, events may be lost"
        ));
    }

    #[test]
    fn kernel_rejection_is_reported_as_an_error() {
        // ARRANGE
        let code = NonZeroI32::new(-17_i32).expect("nonzero errno");
        let mut previous = HashMap::new();

        // ACT
        let result = classify(NetlinkPayload::Error(nack(code.get())), &mut previous);

        // ASSERT
        assert!(matches!(
            result,
            Err(TokioError::Io(error)) if error.raw_os_error() == Some(17_i32)
        ));
    }

    #[test]
    fn acknowledgment_is_ignored() {
        // ARRANGE
        let mut previous = HashMap::new();

        // ACT
        let result = classify(
            NetlinkPayload::Error(ErrorMessage::default()),
            &mut previous,
        );

        // ASSERT
        assert!(matches!(result, Ok(None)));
    }
}
