//! One link reconcile: read, step the machine, apply the output.

use core::hash::BuildHasher;
use std::collections::HashMap;
use std::time::Instant;

use net_controller::effects::{EffectId, LinkEffect};
use net_controller::logic::{LinkInput, LinkMachine};
use net_resource::model::{Link, LinkSpec, LinkStatus};
use net_runtime::Runtime;
use reconcile_api::remote::{Client, ClientError};
use reconcile_core::key::Key;
use reconcile_core::meta::Timestamp;
use reconcile_core::resource::Resource as _;
use reconcile_runtime::audit::{JournalEntry, JournalSink};
use reconcile_runtime::effects::{AnyEffect, EffectResult, EffectSummary};
use reconcile_runtime::machine::Machine as _;
use reconcile_runtime::outcome::{Outcome, RetryClass};
use reconcile_runtime::stages::{ActionSummary, StepBuffer};

use super::{executor, observer, resource};

struct NoopJournal;

impl JournalSink for NoopJournal {
    fn record(&mut self, _entry: JournalEntry<'_>) {}
}

pub(crate) struct Report {
    pub(crate) key: Key,
    pub(crate) generation: u64,
    pub(crate) observed_generation: u64,
    pub(crate) outcome: Outcome,
    pub(crate) duration_ms: u64,
    pub(crate) actions: Vec<ActionSummary>,
    pub(crate) effects: Vec<EffectSummary>,
}

pub(crate) async fn once<R: Runtime, S: BuildHasher>(
    client: &Client,
    runtime: &R,
    machine: &mut LinkMachine,
    effects: &mut HashMap<Key, (EffectId, EffectResult), S>,
    key: &Key,
    now: Instant,
    timestamp: Timestamp,
) -> anyhow::Result<Report> {
    let started = Instant::now();
    let view = match client.get(resource::PLURAL, key.name.as_str()).await {
        Ok(view) => view,
        Err(ClientError::Api(error)) if error.code == "not-found" => {
            return Ok(Report {
                key: *key,
                generation: 0,
                observed_generation: 0,
                outcome: Outcome::Done,
                duration_ms: elapsed(started),
                actions: Vec::new(),
                effects: Vec::new(),
            });
        }
        Err(error) => return Err(error.into()),
    };
    let name = resource::key(&view)?;
    let meta = resource::meta(&view, &name);
    let spec = resource::spec(&view)?;
    let Ok(mut observed) = observer::observe(runtime, &key.name).await else {
        return Ok(Report {
            key: *key,
            generation: view.generation,
            observed_generation: view.observed_generation,
            outcome: Outcome::Retry {
                class: RetryClass::Transient,
            },
            duration_ms: elapsed(started),
            actions: Vec::new(),
            effects: Vec::new(),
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

    Ok(Report {
        key: *key,
        generation: view.generation,
        observed_generation: view.observed_generation,
        outcome,
        duration_ms: elapsed(started),
        actions: buffer
            .actions()
            .map(|action| ActionSummary::from(*action))
            .collect(),
        effects: buffer.effects().map(AnyEffect::summary).collect(),
    })
}

fn elapsed(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}
