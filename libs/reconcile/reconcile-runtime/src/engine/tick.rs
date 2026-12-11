//! One runtime tick: drain watches, then reconcile one key per controller.

use std::sync::mpsc::TryRecvError;

use reconcile_core::key::Kind;

use super::errors::DriverError;
use super::reconcile::{self, Services};
use super::{ControllerRuntime, apply, route};
use crate::audit::ReconcileId;
use crate::clock::Clock;

pub(super) fn pass(
    runtime: &mut ControllerRuntime,
    clock: &dyn Clock,
) -> Result<bool, DriverError> {
    let mut worked = false;
    let now = clock.now();

    if !runtime.shutdown {
        worked = drain_all(runtime)?;
    }

    for controller_index in 0..runtime.controllers.len() {
        let Some(controller) = runtime.controllers.get_mut(controller_index) else {
            continue;
        };
        let definition = *controller.definition();
        let Some(queue) = runtime.queues.get(controller_index) else {
            continue;
        };
        let Some(ticket) = queue.get(now) else {
            continue;
        };
        let key = *ticket.key();
        let Some(limiter) = runtime.limiters.get_mut(controller_index) else {
            continue;
        };
        let reconcile_id = ReconcileId::new(runtime.next_reconcile_id);
        runtime.next_reconcile_id = runtime.next_reconcile_id.saturating_add(1);
        let services = Services {
            store: runtime.store.as_mut(),
            executor: runtime.executor.as_mut(),
            observer: runtime.observer.as_mut(),
            journal: runtime.journal.as_mut(),
        };
        let outcome = reconcile::one(services, controller, &key, reconcile_id, clock);
        apply::outcome(queue, limiter, definition.name, &key, outcome, clock.now())?;
        drop(ticket);
        worked = true;
    }

    Ok(worked)
}

fn drain_all(runtime: &mut ControllerRuntime) -> Result<bool, DriverError> {
    let mut worked = false;
    for controller_index in 0..runtime.controllers.len() {
        let Some(controller) = runtime.controllers.get(controller_index) else {
            continue;
        };
        let definition = *controller.definition();
        for (stream_index, kind) in definition.inputs.iter().copied().enumerate() {
            worked = drain(
                runtime,
                controller_index,
                stream_index,
                definition.name,
                kind,
            )? || worked;
        }
    }

    Ok(worked)
}

fn drain(
    runtime: &mut ControllerRuntime,
    controller_index: usize,
    stream_index: usize,
    controller: &'static str,
    kind: Kind,
) -> Result<bool, DriverError> {
    let Some(stream) = runtime
        .watches
        .get(controller_index)
        .and_then(|streams| streams.get(stream_index))
    else {
        return Ok(false);
    };
    let Some(queue) = runtime.queues.get_mut(controller_index) else {
        return Ok(false);
    };
    let mut worked = false;
    loop {
        let event = match stream.try_recv() {
            Ok(event) => event,
            Err(TryRecvError::Empty) => return Ok(worked),
            Err(TryRecvError::Disconnected) => {
                return Err(DriverError::SyncFailed { controller, kind });
            }
        };
        route::event(&*runtime.store, queue, controller, kind, event)?;
        worked = true;
    }
}
