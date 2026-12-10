//! Link controller loop: watch, reconcile, execute, and reschedule.

use core::hash::BuildHasher;
use core::time::Duration;
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use net_controller::effects::{EffectId, LinkEffect};
use net_controller::logic::{LinkInput, LinkMachine};
use net_resource::model::{Link, LinkSpec, LinkStatus};
use net_runtime::Runtime;
use reconcile_api::remote::{Client, ClientError};
use reconcile_api::wire::WatchEventJson;
use reconcile_core::key::Key;
use reconcile_core::meta::Timestamp;
use reconcile_core::resource::Resource as _;
use reconcile_runtime::audit::{JournalEntry, JournalSink};
use reconcile_runtime::effects::EffectResult;
use reconcile_runtime::machine::Machine as _;
use reconcile_runtime::outcome::{Outcome, RetryClass};
use reconcile_runtime::stages::StepBuffer;

use super::{executor, observer, resource};

const CONNECT_RETRY: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_secs(1);

struct NoopJournal;

impl JournalSink for NoopJournal {
    fn record(&mut self, _entry: JournalEntry<'_>) {}
}

/// Runs the link controller against the resource API socket.
///
/// # Errors
///
/// Returns the error the API client or a machine step reports.
pub async fn run<R: Runtime + Send + Sync>(socket: &str, runtime: R) -> anyhow::Result<()> {
    let client = connect(socket).await;
    let mut events = client.watch(resource::PLURAL, 0).await?;
    let mut machine = LinkMachine::new();
    let mut effects: HashMap<Key, (EffectId, EffectResult)> = HashMap::new();
    let mut pending: HashMap<Key, Instant> = HashMap::new();
    let start = Instant::now();

    loop {
        let due = pending.values().copied().min();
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
                if let Err(error) = handle_event(event, &client, &runtime, &mut machine, &mut effects, &mut pending, start).await {
                    kmsg::warn!("link event handling failed: {error}");
                }
            }
            () = wake => {
                if let Err(error) = reconcile_due(&client, &runtime, &mut machine, &mut effects, &mut pending, start).await {
                    kmsg::warn!("link reconcile sweep failed: {error}");
                }
            }
        }
    }
}

/// Reconciles one link resource once and applies the machine output.
///
/// # Errors
///
/// Returns the error the API client or a machine step reports.
pub async fn reconcile_once<R: Runtime, S: BuildHasher>(
    client: &Client,
    runtime: &R,
    machine: &mut LinkMachine,
    effects: &mut HashMap<Key, (EffectId, EffectResult), S>,
    key: &Key,
    now: Instant,
    timestamp: Timestamp,
) -> anyhow::Result<Outcome> {
    let view = match client.get(resource::PLURAL, key.name.as_str()).await {
        Ok(view) => view,
        Err(ClientError::Api(error)) if error.code == "not-found" => return Ok(Outcome::Done),
        Err(error) => return Err(error.into()),
    };
    let name = resource::key(&view)?;
    let meta = resource::meta(&view, &name);
    let spec = resource::spec(&view)?;
    let Ok(mut observed) = observer::observe(runtime, &key.name).await else {
        return Ok(Outcome::Retry {
            class: RetryClass::Transient,
        });
    };
    observed.conditions = resource::status(&view)?.conditions;
    let link = Link::new(meta, spec, observed.clone());
    let input = LinkInput {
        key: *key,
        link: Some(link),
        effect: effects.remove(key),
        timestamp,
    };
    let mut buffer: StepBuffer<LinkSpec, LinkStatus, LinkEffect> = StepBuffer::new();
    let mut journal = NoopJournal;
    let outcome = machine
        .step(now, input, &mut buffer, &mut journal)
        .map_err(|error| anyhow::anyhow!("link machine step failed: {error}"))?;

    resource::apply_status(client, &view, &mut observed, &buffer).await?;
    resource::apply_actions(client, key, &buffer).await?;
    executor::apply_effects(runtime, key, effects, &buffer).await;

    Ok(outcome)
}

async fn handle_event<R: Runtime, S: BuildHasher>(
    event: WatchEventJson,
    client: &Client,
    runtime: &R,
    machine: &mut LinkMachine,
    effects: &mut HashMap<Key, (EffectId, EffectResult), S>,
    pending: &mut HashMap<Key, Instant>,
    start: Instant,
) -> anyhow::Result<()> {
    match event {
        WatchEventJson::Added { resource } | WatchEventJson::Modified { new: resource, .. } => {
            let key = resource::key(&resource)?;
            reconcile_key(client, runtime, machine, effects, pending, &key, start).await?;
        }
        WatchEventJson::Deleted { resource } => {
            let key = resource::key(&resource)?;
            let _removed = pending.remove(&key);
            let _removed = effects.remove(&key);
        }
        WatchEventJson::Bookmark { .. } => {}
        WatchEventJson::Resync => {
            for view in client.list(resource::PLURAL).await? {
                let key = resource::key(&view)?;
                reconcile_key(client, runtime, machine, effects, pending, &key, start).await?;
            }
        }
    }

    Ok(())
}

async fn reconcile_due<R: Runtime, S: BuildHasher>(
    client: &Client,
    runtime: &R,
    machine: &mut LinkMachine,
    effects: &mut HashMap<Key, (EffectId, EffectResult), S>,
    pending: &mut HashMap<Key, Instant>,
    start: Instant,
) -> anyhow::Result<()> {
    let now = Instant::now();
    let due: Vec<Key> = pending
        .iter()
        .filter(|&(_, instant)| *instant <= now)
        .map(|(key, _)| *key)
        .collect();

    for key in due {
        let _removed = pending.remove(&key);
        reconcile_key(client, runtime, machine, effects, pending, &key, start).await?;
    }

    Ok(())
}

async fn reconcile_key<R: Runtime, S: BuildHasher>(
    client: &Client,
    runtime: &R,
    machine: &mut LinkMachine,
    effects: &mut HashMap<Key, (EffectId, EffectResult), S>,
    pending: &mut HashMap<Key, Instant>,
    key: &Key,
    start: Instant,
) -> anyhow::Result<()> {
    let now = Instant::now();
    let elapsed = now.saturating_duration_since(start);
    let stamp = Timestamp::new(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX));
    let outcome = reconcile_once(client, runtime, machine, effects, key, now, stamp).await;

    // A key is only tracked again when its outcome asks for another pass.
    let _removed = pending.remove(key);

    match outcome {
        Ok(Outcome::Requeue { after }) => schedule(pending, key, now, after),
        Ok(Outcome::Retry {
            class: RetryClass::Transient,
        }) => schedule(pending, key, now, RETRY),
        Ok(Outcome::Blocked { until, .. }) => {
            let _inserted = pending.insert(*key, until);
        }
        Ok(_) => {}
        Err(error) => {
            kmsg::warn!("link reconcile failed for {}: {error}", key.name.as_str());
            schedule(pending, key, now, RETRY);
        }
    }

    Ok(())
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
