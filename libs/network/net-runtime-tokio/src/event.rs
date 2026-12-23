//! Unsolicited rtnetlink notifications mapped to domain link events.

use std::collections::HashMap;
use std::io;

use futures_util::StreamExt as _;
use netlink_linux::Message;
use netlink_linux::reply::Outcome;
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
    let message = state
        .messages
        .next()
        .await
        .map(|(message, _source)| message);

    classify_stream(message, &mut state.previous)
}

fn classify_stream(
    message: Option<Message>,
    previous: &mut HashMap<LinkId, LinkState>,
) -> Result<Option<LinkEvent>> {
    match message {
        Some(message) => classify(netlink_linux::reply::classify(message), previous),
        None => Err(TokioError::Io(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "netlink event stream closed",
        ))),
    }
}

fn classify(
    outcome: Outcome,
    previous: &mut HashMap<LinkId, LinkState>,
) -> Result<Option<LinkEvent>> {
    match outcome {
        Outcome::Reject(error) => Err(TokioError::Io(error)),
        Outcome::Overrun => Err(TokioError::Io(io::Error::other(
            "netlink event buffer overran, events may be lost",
        ))),
        Outcome::Reply(message) => Ok(classify_reply(&message, previous)),
        Outcome::Ack | Outcome::Other => Ok(None),
    }
}

fn classify_reply(
    message: &Message,
    previous: &mut HashMap<LinkId, LinkState>,
) -> Option<LinkEvent> {
    if let Some(id) = netlink_linux::parse::deleted_link(message) {
        previous.remove(&id);
    }

    let state = netlink_linux::parse::link(message).map(|link| (link.id, link.state()));
    let known = state.and_then(|(id, _)| previous.get(&id).copied());
    let event = netlink_linux::parse::event(message, known);

    if let Some((id, link_state)) = state {
        previous.insert(id, link_state);
    }

    event
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let result = classify(Outcome::Overrun, &mut previous);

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
        let mut previous = HashMap::new();

        // ACT
        let result = classify(
            Outcome::Reject(io::Error::from_raw_os_error(17_i32)),
            &mut previous,
        );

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
        let result = classify(Outcome::Ack, &mut previous);

        // ASSERT
        assert!(matches!(result, Ok(None)));
    }

    #[test]
    fn other_payloads_are_ignored() {
        // ARRANGE
        let mut previous = HashMap::new();

        // ACT
        let result = classify(Outcome::Other, &mut previous);

        // ASSERT
        assert!(matches!(result, Ok(None)));
    }

    #[test]
    fn deletion_removes_previous_state() {
        // ARRANGE
        let mut previous = HashMap::from([(LinkId::new(7), LinkState::Up)]);
        let message = netlink_linux::request::delete_link(7);

        // ACT
        let result = classify(Outcome::Reply(message), &mut previous);

        // ASSERT
        assert!(matches!(result, Ok(None)));
        assert!(!previous.contains_key(&LinkId::new(7)));
    }
}
