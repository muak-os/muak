//! Link controller loop: watch, reconcile, execute, and reschedule.

use core::time::Duration;
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use net_controller::effects::EffectId;
use net_controller::logic::LinkMachine;
use net_runtime::Runtime;
use reconcile_api::remote::Client;
use reconcile_api::wire::WatchEventJson;
use reconcile_core::key::Key;
use reconcile_core::meta::Timestamp;
use reconcile_runtime::effects::EffectResult;
use reconcile_runtime::outcome::{Outcome, RetryClass};

use super::{journal, reconcile, resource};

const CONNECT_RETRY: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_secs(1);

struct State {
    machine: LinkMachine,
    effects: HashMap<Key, (EffectId, EffectResult)>,
    pending: HashMap<Key, Instant>,
    reconcile_id: u64,
    start: Instant,
}

impl State {
    fn new(start: Instant) -> Self {
        Self {
            machine: LinkMachine::new(),
            effects: HashMap::new(),
            pending: HashMap::new(),
            reconcile_id: 0,
            start,
        }
    }

    async fn reconcile_key<R: Runtime>(
        &mut self,
        client: &Client,
        runtime: &R,
        key: &Key,
    ) -> anyhow::Result<()> {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.start);
        let stamp = Timestamp::new(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX));
        let outcome = reconcile::once(
            client,
            runtime,
            &mut self.machine,
            &mut self.effects,
            key,
            now,
            stamp,
        )
        .await;
        let _removed = self.pending.remove(key);
        self.reconcile_id = self.reconcile_id.saturating_add(1);

        match outcome {
            Ok(report) => {
                journal::post(client, self.reconcile_id, &report).await;
                reschedule(&mut self.pending, key, now, report.outcome);
            }
            Err(error) => {
                kmsg::warn!("link reconcile failed for {}: {error}", key.name.as_str());
                schedule(&mut self.pending, key, now, RETRY);
            }
        }

        Ok(())
    }

    fn forget(&mut self, key: &Key) {
        let _removed = self.pending.remove(key);
        let _removed = self.effects.remove(key);
    }
}

/// Runs the link controller against the resource API socket.
///
/// # Errors
///
/// Returns the error the API client reports while opening the watch stream.
pub async fn run<R: Runtime + Send + Sync>(socket: &str, runtime: R) -> anyhow::Result<()> {
    let client = connect(socket).await;
    let mut events = client.watch(resource::PLURAL, 0).await?;
    let mut state = State::new(Instant::now());

    loop {
        let due = state.pending.values().copied().min();
        let wake = async {
            match due {
                Some(instant) => tokio::time::sleep_until(instant.into()).await,
                None => core::future::pending::<()>().await,
            }
        };

        tokio::select! {
            event = events.next() => {
                let Some(event) = event else {
                    return Ok(());
                };
                let event = match event {
                    Ok(event) => event,
                    Err(error) => {
                        kmsg::warn!("link watch stream failed: {error}");
                        return Ok(());
                    }
                };
                if let Err(error) = handle_event(event, &client, &runtime, &mut state).await {
                    kmsg::warn!("link event handling failed: {error}");
                }
            }
            () = wake => {
                if let Err(error) = reconcile_due(&client, &runtime, &mut state).await {
                    kmsg::warn!("link reconcile sweep failed: {error}");
                }
            }
        }
    }
}

async fn handle_event<R: Runtime>(
    event: WatchEventJson,
    client: &Client,
    runtime: &R,
    state: &mut State,
) -> anyhow::Result<()> {
    match event {
        WatchEventJson::Added { resource } | WatchEventJson::Modified { new: resource, .. } => {
            let key = resource::key(&resource)?;
            state.reconcile_key(client, runtime, &key).await?;
        }
        WatchEventJson::Deleted { resource } => {
            let key = resource::key(&resource)?;
            state.forget(&key);
        }
        WatchEventJson::Bookmark { .. } => {}
        WatchEventJson::Resync => {
            for view in client.list(resource::PLURAL).await? {
                let key = resource::key(&view)?;
                state.reconcile_key(client, runtime, &key).await?;
            }
        }
    }

    Ok(())
}

async fn reconcile_due<R: Runtime>(
    client: &Client,
    runtime: &R,
    state: &mut State,
) -> anyhow::Result<()> {
    let now = Instant::now();
    let due: Vec<Key> = state
        .pending
        .iter()
        .filter(|&(_, instant)| *instant <= now)
        .map(|(key, _)| *key)
        .collect();

    for key in due {
        state.reconcile_key(client, runtime, &key).await?;
    }

    Ok(())
}

fn reschedule(pending: &mut HashMap<Key, Instant>, key: &Key, now: Instant, outcome: Outcome) {
    match outcome {
        Outcome::Requeue { after } => schedule(pending, key, now, after),
        Outcome::Retry {
            class: RetryClass::Transient,
        } => schedule(pending, key, now, RETRY),
        Outcome::Blocked { until, .. } => {
            let _inserted = pending.insert(*key, until);
        }
        Outcome::Done
        | Outcome::Retry {
            class: RetryClass::Permanent,
        }
        | Outcome::Terminal { .. } => {}
    }
}

fn schedule(pending: &mut HashMap<Key, Instant>, key: &Key, now: Instant, delay: Duration) {
    let _inserted = pending.insert(*key, now.checked_add(delay).unwrap_or(now));
}

async fn connect(socket: &str) -> Client {
    loop {
        match Client::connect(Path::new(socket)).await {
            Ok(client) => return client,
            Err(_) => tokio::time::sleep(CONNECT_RETRY).await,
        }
    }
}
