//! Shared runtime loop driving watcher events, work queue, and timer waits.

use std::path::PathBuf;

use reconcile_client::catalog::ResolvedKind;

use super::worker::State;
use super::{Config, Worker};
use crate::clock::Timer;
use crate::feed::{Event, Watcher};

enum WaitOutcome {
    Event(Event),
    Closed,
    TimedOut,
}

pub(super) async fn serve<H: Worker, T: Timer>(
    socket: PathBuf,
    kinds: Vec<ResolvedKind>,
    config: Config,
    mut timer: T,
    handler: H,
    mut watcher: Watcher,
) {
    let mut worker = State::new(socket, kinds, &config, handler, timer.now_ms());

    loop {
        drain_events(&mut worker, &mut watcher, &timer);
        let now = timer.now_ms();
        if let Some(key) = worker.pop_ready(now) {
            worker.process_key(key, &mut timer).await;
            continue;
        }
        let delay = worker.next_due_ms(now).map(|due| due.saturating_sub(now));
        let outcome = match delay {
            Some(delay) if delay > 0 => wait_timed(&mut watcher, &mut timer, delay).await,
            _ => next_event(&mut watcher).await,
        };
        match outcome {
            WaitOutcome::Event(event) => {
                let now = timer.now_ms();
                worker.apply_event(&event, now);
            }
            WaitOutcome::Closed => break,
            WaitOutcome::TimedOut => {}
        }
    }
}

fn drain_events<H: Worker, T: Timer>(worker: &mut State<H>, watcher: &mut Watcher, timer: &T) {
    while let Some(event) = watcher.try_next_event() {
        let now = timer.now_ms();
        worker.apply_event(&event, now);
    }
}

async fn next_event(watcher: &mut Watcher) -> WaitOutcome {
    match watcher.next_event().await {
        Some(event) => WaitOutcome::Event(event),
        None => WaitOutcome::Closed,
    }
}

async fn wait_timed<T: Timer>(watcher: &mut Watcher, timer: &mut T, delay: u64) -> WaitOutcome {
    tokio::select! {
        event = watcher.next_event() => match event {
            Some(event) => WaitOutcome::Event(event),
            None => WaitOutcome::Closed,
        },
        () = timer.sleep_ms(delay) => WaitOutcome::TimedOut,
    }
}
