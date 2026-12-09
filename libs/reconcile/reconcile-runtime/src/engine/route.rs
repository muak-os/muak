//! Routing of watch events into a controller work queue.

use reconcile_core::key::{Key, Kind};
use reconcile_queue::jobs::WorkQueue;
use reconcile_store::events::WatchEvent;
use reconcile_store::store::{Selector, Store};

use super::errors::DriverError;

pub(super) fn event(
    store: &dyn Store,
    queue: &mut WorkQueue<Key>,
    controller: &'static str,
    kind: Kind,
    event: WatchEvent,
) -> Result<(), DriverError> {
    match event {
        WatchEvent::Added(view) | WatchEvent::Deleted(view) => add(queue, controller, *view.key())?,
        WatchEvent::Modified { new, .. } => add(queue, controller, *new.key())?,
        WatchEvent::Bookmark(_) => {}
        WatchEvent::Resync => {
            let views = store
                .list(kind, &Selector::all())
                .map_err(|error| DriverError::Store { error })?;
            for view in views {
                add(queue, controller, *view.key())?;
            }
        }
    }

    Ok(())
}

fn add(queue: &mut WorkQueue<Key>, controller: &'static str, key: Key) -> Result<(), DriverError> {
    queue
        .add(key)
        .map_err(|error| DriverError::Queue { controller, error })
}
