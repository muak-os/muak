//! `describe` command: show one resource with its conditions and journal.

use std::path::Path;

use anyhow::{Context as _, Result};
use reconcile_api::remote::Client;
use reconcile_api::specs::StatusJson as _;
use reconcile_api::wire::{JournalOutcomeJson, JournalRecordJson, ResourceJson};
use reconcile_core::condition::{Set, State};
use reconcile_core::definition::Definition;
use serde_json::Value;
use tui::console::Console;
use tui::screen::ansi::Ansi;
use tui::size::Size;
use tui::style::Theme;
use tui::table::{Cell, Table};

use super::{connect, lookup};

/// Resource and journal read by the `describe` command.
pub struct Description {
    /// Stored resource including metadata, spec, and status.
    pub resource: ResourceJson,
    /// Journal records of the resource, oldest first.
    pub journal: Vec<JournalRecordJson>,
}

/// Handles the `describe` command: reads the named resource and prints it.
///
/// # Errors
///
/// Returns an error when the resource kind is unknown, the socket cannot be
/// reached, the API rejects a read, or the description cannot be rendered.
pub(crate) async fn handle(
    socket: &Path,
    resource: &str,
    name: &str,
    console: &Console,
) -> Result<()> {
    let definition = lookup(resource)?;
    let client = connect(socket).await?;
    let description = load(&client, definition, name).await?;

    console.write(&render(&description)?)?;

    Ok(())
}

/// Reads the named resource and its journal.
///
/// # Errors
///
/// Returns an error when the resource cannot be read or its journal cannot be
/// read.
pub async fn load(client: &Client, definition: &Definition, name: &str) -> Result<Description> {
    let resource = client
        .get(definition.plural, name)
        .await
        .with_context(|| format!("cannot get {} {name}", definition.plural))?;
    let journal = client
        .journal(definition.plural, name)
        .await
        .with_context(|| format!("cannot read the journal of {} {name}", definition.plural))?;

    Ok(Description { resource, journal })
}

/// Renders `description` as metadata, spec, status, conditions, and journal.
///
/// # Errors
///
/// Returns an error when the spec or status cannot be serialized as JSON or a
/// table cannot be rendered.
pub fn render(description: &Description) -> Result<String> {
    let mut out = meta(&description.resource);
    out.push_str("\nspec:\n");
    out.push_str(&serde_json::to_string_pretty(&description.resource.spec)?);
    out.push_str("\n\nstatus:\n");
    out.push_str(&serde_json::to_string_pretty(&description.resource.status)?);
    out.push_str("\n\nconditions:\n");
    out.push_str(&conditions(&description.resource.status)?);
    out.push_str("\njournal:\n");
    out.push_str(&journal(&description.journal));

    Ok(out)
}

fn meta(resource: &ResourceJson) -> String {
    let deletion = resource
        .deletion_timestamp
        .map_or_else(|| String::from("-"), |timestamp| timestamp.to_string());
    let finalizers = if resource.finalizers.is_empty() {
        String::from("-")
    } else {
        resource.finalizers.join(", ")
    };

    format!(
        "api_version: {}\nnamespace: {}\nkind: {}\nname: {}\nuid: {}\ngeneration: {}\nresource_version: {}\nobserved_generation: {}\ndeletion_timestamp: {deletion}\nfinalizers: {finalizers}\n",
        resource.api_version,
        resource.namespace,
        resource.kind,
        resource.name,
        resource.uid,
        resource.generation,
        resource.resource_version,
        resource.observed_generation,
    )
}

fn conditions(status: &Value) -> Result<String> {
    let Some(conditions) = decode_conditions(status) else {
        return Ok(String::from("none\n"));
    };
    if conditions.is_empty() {
        return Ok(String::from("none\n"));
    }

    let mut table = Table::new().header(&[
        "TYPE",
        "STATUS",
        "REASON",
        "MESSAGE",
        "OBSERVED",
        "TRANSITION",
    ]);
    for condition in conditions.iter() {
        table = table.row_cells(vec![
            Cell::plain(condition.type_.as_str()),
            Cell::plain(state(condition.status)),
            Cell::plain(condition.reason.as_str()),
            Cell::plain(condition.message.as_str()),
            Cell::plain(condition.observed_generation.get().to_string()),
            Cell::plain(condition.last_transition_time.get().to_string()),
        ]);
    }

    render_table(&table)
}

fn decode_conditions(status: &Value) -> Option<Set> {
    let decoded = net_resource::wire::LINK_STATUS_JSON.decode(status).ok()?;

    decoded
        .downcast_ref::<net_resource::model::LinkStatus>()
        .map(|status| status.conditions)
}

const fn state(state: State) -> &'static str {
    match state {
        State::True => "True",
        State::False => "False",
        State::Unknown => "Unknown",
    }
}

fn journal(records: &[JournalRecordJson]) -> String {
    if records.is_empty() {
        return String::from("no journal entries\n");
    }

    records.iter().map(record).collect()
}

fn record(record: &JournalRecordJson) -> String {
    let actions = if record.actions.is_empty() {
        String::from("-")
    } else {
        record
            .actions
            .iter()
            .map(|action| format!("{}={}", action.action, action.value))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let effects = if record.effects.is_empty() {
        String::from("-")
    } else {
        record
            .effects
            .iter()
            .map(|effect| effect.kind.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let detail = record.detail.as_deref().unwrap_or("-");

    format!(
        "  reconcile_id: {}\n  controller: {}\n  outcome: {}\n  detail: {detail}\n  duration_ms: {}\n  generation: {}\n  observed_generation: {}\n  actions: {actions}\n  effects: {effects}\n\n",
        record.reconcile_id,
        record.controller,
        outcome(record.outcome),
        record.duration_ms,
        record.generation,
        record.observed_generation,
    )
}

const fn outcome(outcome: JournalOutcomeJson) -> &'static str {
    match outcome {
        JournalOutcomeJson::Done => "done",
        JournalOutcomeJson::Requeue => "requeue",
        JournalOutcomeJson::Retry => "retry",
        JournalOutcomeJson::Terminal => "terminal",
        JournalOutcomeJson::Blocked => "blocked",
    }
}

fn render_table(table: &Table) -> Result<String> {
    let mut screen = Ansi::new(Vec::new(), Size::default());
    table.render(&mut screen, Theme::plain())?;

    String::from_utf8(screen.into_inner())
        .map_err(|error| anyhow::anyhow!("cannot render the table: {error}"))
}
