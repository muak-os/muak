//! Sync gate that waits for every controller watch to replay its state.

use core::time::Duration;
use std::sync::mpsc::TryRecvError;
use std::time::Instant;

use reconcile_core::key::Kind;
use reconcile_store::events::WatchEvent;

use super::errors::DriverError;
use super::{ControllerRuntime, route};
use crate::clock::Clock;
use crate::definitions::ControllerDefinition;

pub(super) fn all(runtime: &mut ControllerRuntime, clock: &dyn Clock) -> Result<(), DriverError> {
    for controller_index in 0..runtime.controllers.len() {
        let Some(controller) = runtime.controllers.get(controller_index) else {
            continue;
        };
        let definition = *controller.definition();
        let deadline = clock
            .now()
            .checked_add(definition.sync_timeout)
            .unwrap_or_else(|| clock.now());
        for (stream_index, kind) in definition.inputs.iter().copied().enumerate() {
            stream(
                runtime,
                clock,
                controller_index,
                stream_index,
                &definition,
                kind,
                deadline,
            )?;
        }
    }

    Ok(())
}

fn stream(
    runtime: &mut ControllerRuntime,
    clock: &dyn Clock,
    controller_index: usize,
    stream_index: usize,
    definition: &ControllerDefinition,
    kind: Kind,
    deadline: Instant,
) -> Result<(), DriverError> {
    let Some(stream) = runtime
        .watches
        .get(controller_index)
        .and_then(|streams| streams.get(stream_index))
    else {
        return Err(DriverError::SyncFailed {
            controller: definition.name,
            kind,
        });
    };
    let Some(queue) = runtime.queues.get_mut(controller_index) else {
        return Ok(());
    };
    loop {
        match stream.try_recv() {
            Ok(WatchEvent::Bookmark(_)) => return Ok(()),
            Ok(event) => route::event(&*runtime.store, queue, definition.name, kind, event)?,
            Err(TryRecvError::Disconnected) => {
                return Err(DriverError::SyncFailed {
                    controller: definition.name,
                    kind,
                });
            }
            Err(TryRecvError::Empty) => wait(clock, deadline, definition.name, kind)?,
        }
    }
}

fn wait(
    clock: &dyn Clock,
    deadline: Instant,
    controller: &'static str,
    kind: Kind,
) -> Result<(), DriverError> {
    if clock.now() >= deadline {
        return Err(DriverError::SyncTimeout { controller, kind });
    }
    clock.sleep(Duration::from_millis(1));

    Ok(())
}
