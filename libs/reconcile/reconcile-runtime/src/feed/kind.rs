//! Per-kind watch loop with initial replay, relist resync, and backoff reconnect.

use std::path::{Path, PathBuf};

use reconcile_client::catalog::ResolvedKind;
use reconcile_client_unix::events::WatchStream;
use reconcile_client_unix::transport::{ApiClient, ListSnapshot};
use tokio::sync::mpsc::UnboundedSender;

use super::stream::{self, End};
use super::{Config, Event, connected};
use crate::cache::Cache;
use crate::clock::{Timer, backoff_ms};

enum Initial {
    Opened(WatchStream),
    Retry,
    Relist,
}

enum Reconnect {
    Stopped,
    Progress { progressed: bool },
}

pub(super) async fn run<T: Timer>(
    socket: PathBuf,
    kind: ResolvedKind,
    config: Config,
    mut timer: T,
    sender: UnboundedSender<Event>,
) {
    let mut client: Option<ApiClient> = None;
    let mut cache = Cache::new();
    let Some(mut failures) = initial_phase(
        &mut client,
        &mut cache,
        &socket,
        &kind,
        &config,
        &mut timer,
        &sender,
    )
    .await
    else {
        return;
    };

    loop {
        sleep_backoff(&mut timer, &config, failures).await;
        failures = failures.saturating_add(1);
        match reconnect_once(&mut client, &socket, &kind, &mut cache, &sender).await {
            Reconnect::Stopped => return,
            Reconnect::Progress { progressed } => {
                failures = reset_failures(failures, progressed);
            }
        }
        client = None;
    }
}

async fn initial_phase<T: Timer>(
    client: &mut Option<ApiClient>,
    cache: &mut Cache,
    socket: &Path,
    kind: &ResolvedKind,
    config: &Config,
    timer: &mut T,
    sender: &UnboundedSender<Event>,
) -> Option<u32> {
    let mut failures = 0;

    loop {
        match initial_open(client, socket, kind).await {
            Initial::Retry => {
                sleep_backoff(timer, config, failures).await;
                failures = failures.saturating_add(1);
            }
            Initial::Relist => {
                *client = None;
                return Some(failures);
            }
            Initial::Opened(events) => {
                failures = finish_initial(stream::consume(events, cache, sender).await, failures)?;
                *client = None;
                return Some(failures);
            }
        }
    }
}

async fn initial_open(
    client: &mut Option<ApiClient>,
    socket: &Path,
    kind: &ResolvedKind,
) -> Initial {
    let Some(api) = connected(client, socket).await.ok() else {
        return Initial::Retry;
    };

    match api.watch_events(kind, 0).await {
        Ok(events) => Initial::Opened(events),
        Err(_) => Initial::Relist,
    }
}

const fn finish_initial(end: End, failures: u32) -> Option<u32> {
    match end {
        End::Stopped => None,
        End::Ended { progressed } => Some(reset_failures(failures, progressed)),
    }
}

async fn reconnect_once(
    client: &mut Option<ApiClient>,
    socket: &Path,
    kind: &ResolvedKind,
    cache: &mut Cache,
    sender: &UnboundedSender<Event>,
) -> Reconnect {
    let Some(api) = connected(client, socket).await.ok() else {
        return Reconnect::Progress { progressed: false };
    };
    let Ok(snapshot) = api.list_all(kind).await else {
        return Reconnect::Progress { progressed: false };
    };
    if !emit_snapshot(cache, snapshot, sender) {
        return Reconnect::Stopped;
    }
    let from = cache.resource_version().unwrap_or(0);

    match api.watch_events(kind, from).await {
        Ok(events) => match stream::consume(events, cache, sender).await {
            End::Stopped => Reconnect::Stopped,
            End::Ended { progressed } => Reconnect::Progress { progressed },
        },
        Err(_) => Reconnect::Progress { progressed: false },
    }
}

fn emit_snapshot(
    cache: &mut Cache,
    snapshot: ListSnapshot,
    sender: &UnboundedSender<Event>,
) -> bool {
    let version = snapshot.resource_version;
    let sent = cache
        .reconcile(snapshot.items, version)
        .into_iter()
        .all(|event| sender.send(event).is_ok());
    if !sent {
        return false;
    }

    sender
        .send(Event::Bookmark {
            resource_version: version,
        })
        .is_ok()
}

const fn reset_failures(failures: u32, progressed: bool) -> u32 {
    if progressed { 0 } else { failures }
}

async fn sleep_backoff<T: Timer>(timer: &mut T, config: &Config, failures: u32) {
    let delay = backoff_ms(config.base_delay_ms, config.max_delay_ms, failures);

    timer.sleep_ms(delay).await;
}
