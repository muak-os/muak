//! Watch stream event parsing, cache updates, and downstream event forwarding.

use reconcile_api_unix::client::LineStream;
use tokio::sync::mpsc::UnboundedSender;

use super::Event;
use super::parse::{self, ResourceChange, WireEvent};
use crate::wire::object::Resource;
use crate::wire::store::Cache;

#[derive(Clone, Copy)]
pub(super) enum End {
    Stopped,
    Ended { progressed: bool },
}

enum EventOutcome {
    Continue,
    Resync,
    Stopped,
}

pub(super) async fn consume(
    mut lines: LineStream,
    cache: &mut Cache,
    sender: &UnboundedSender<Event>,
) -> End {
    let mut progressed = false;
    loop {
        let Ok(Some(line)) = lines.next_line().await else {
            return End::Ended { progressed };
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
            return End::Ended { progressed };
        };
        let Ok(event) = parse::wire_event(value) else {
            return End::Ended { progressed };
        };
        match apply_event(event, cache, sender) {
            EventOutcome::Continue => progressed = true,
            EventOutcome::Resync => return End::Ended { progressed },
            EventOutcome::Stopped => return End::Stopped,
        }
    }
}

fn apply_event(
    event: WireEvent,
    cache: &mut Cache,
    sender: &UnboundedSender<Event>,
) -> EventOutcome {
    match event {
        WireEvent::Resync => EventOutcome::Resync,
        WireEvent::Bookmark { resource_version } => {
            cache.set_resource_version(resource_version);
            let sent = sender.send(Event::Bookmark { resource_version }).is_ok();
            if sent {
                EventOutcome::Continue
            } else {
                EventOutcome::Stopped
            }
        }
        WireEvent::Resource { change, resource } => apply_resource(change, resource, cache, sender),
    }
}

fn apply_resource(
    change: ResourceChange,
    resource: Resource,
    cache: &mut Cache,
    sender: &UnboundedSender<Event>,
) -> EventOutcome {
    let key = resource.key();
    let event = match change {
        ResourceChange::Added => {
            cache.insert(key.clone(), resource.clone());
            Event::Added { key, resource }
        }
        ResourceChange::Modified => {
            cache.insert(key.clone(), resource.clone());
            Event::Modified { key, resource }
        }
        ResourceChange::Deleted => {
            cache.remove(&key);
            Event::Deleted { key, resource }
        }
    };
    if sender.send(event).is_err() {
        return EventOutcome::Stopped;
    }

    EventOutcome::Continue
}
