//! Journal records posted from the link controller.

use reconcile_api::remote::Client;
use reconcile_api::wire::{
    ActionSummaryJson, EffectSummaryJson, JournalOutcomeJson, JournalRecordJson, KeyJson,
};
use reconcile_runtime::outcome::{Outcome, RetryClass};

use super::reconcile::Report;

pub(crate) async fn post(client: &Client, reconcile_id: u64, report: &Report) {
    let entry = record(reconcile_id, report);
    if let Err(error) = client.record_journal(&entry).await {
        kmsg::warn!(
            "link journal write failed for {}: {error}",
            report.key.name.as_str()
        );
    }
}

fn record(reconcile_id: u64, report: &Report) -> JournalRecordJson {
    let (outcome, detail) = describe(report.outcome);

    JournalRecordJson {
        reconcile_id,
        controller: String::from("link"),
        key: KeyJson::from(&report.key),
        generation: report.generation,
        observed_generation: report.observed_generation,
        outcome,
        detail,
        duration_ms: report.duration_ms,
        actions: report
            .actions
            .iter()
            .map(|action| ActionSummaryJson {
                action: action.action.to_owned(),
                value: action.value.to_owned(),
            })
            .collect(),
        effects: report
            .effects
            .iter()
            .map(|effect| EffectSummaryJson {
                kind: effect.kind.to_owned(),
            })
            .collect(),
    }
}

fn describe(outcome: Outcome) -> (JournalOutcomeJson, Option<String>) {
    match outcome {
        Outcome::Done => (JournalOutcomeJson::Done, None),
        Outcome::Requeue { after } => (
            JournalOutcomeJson::Requeue,
            Some(format!("after {}ms", after.as_millis())),
        ),
        Outcome::Retry { class } => (
            JournalOutcomeJson::Retry,
            Some(match class {
                RetryClass::Transient => String::from("transient"),
                RetryClass::Permanent => String::from("permanent"),
            }),
        ),
        Outcome::Terminal { reason } => (
            JournalOutcomeJson::Terminal,
            Some(reason.as_str().to_owned()),
        ),
        Outcome::Blocked { until, reason } => (
            JournalOutcomeJson::Blocked,
            Some(format!("{} until {until:?}", reason.as_str())),
        ),
    }
}
