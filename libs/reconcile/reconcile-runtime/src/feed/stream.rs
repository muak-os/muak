//! Typed watch event consumption, cache updates, and downstream event forwarding.

use reconcile_client::wire::events::WatchEvent;
use reconcile_client::wire::object::Resource;
use reconcile_client_unix::events::WatchStream;
use tokio::sync::mpsc::UnboundedSender;

use super::Event;
use crate::cache::Cache;

#[derive(Clone, Copy)]
pub(super) enum End {
    Stopped,
    Ended { progressed: bool },
}

#[derive(Clone, Copy)]
enum EventOutcome {
    Continue,
    Resync,
    Stopped,
}

#[derive(Clone, Copy)]
enum ResourceChange {
    Added,
    Modified,
    Deleted,
}

pub(super) async fn consume(
    mut events: WatchStream,
    cache: &mut Cache,
    sender: &UnboundedSender<Event>,
) -> End {
    let mut progressed = false;
    loop {
        let outcome = match events.next_event().await {
            Ok(Some(WatchEvent::Resync)) => EventOutcome::Resync,
            Ok(Some(WatchEvent::Bookmark { resource_version })) => {
                apply_bookmark(resource_version, cache, sender)
            }
            Ok(Some(WatchEvent::Added(resource))) => {
                apply_resource(ResourceChange::Added, resource, cache, sender)
            }
            Ok(Some(WatchEvent::Modified(resource))) => {
                apply_resource(ResourceChange::Modified, resource, cache, sender)
            }
            Ok(Some(WatchEvent::Deleted(resource))) => {
                apply_resource(ResourceChange::Deleted, resource, cache, sender)
            }
            Ok(None) | Err(_) => return End::Ended { progressed },
        };
        match outcome {
            EventOutcome::Continue => progressed = true,
            EventOutcome::Resync => return End::Ended { progressed },
            EventOutcome::Stopped => return End::Stopped,
        }
    }
}

fn apply_bookmark(
    resource_version: u64,
    cache: &mut Cache,
    sender: &UnboundedSender<Event>,
) -> EventOutcome {
    cache.set_resource_version(resource_version);

    if sender.send(Event::Bookmark { resource_version }).is_ok() {
        EventOutcome::Continue
    } else {
        EventOutcome::Stopped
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

    if sender.send(event).is_ok() {
        EventOutcome::Continue
    } else {
        EventOutcome::Stopped
    }
}
