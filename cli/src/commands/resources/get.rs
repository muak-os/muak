//! `get` command: read one or many resources and render them.

use std::path::Path;

use anyhow::{Context as _, Result};
use reconcile_api::remote::Client;
use reconcile_api::specs::StatusJson;
use reconcile_api::wire::ResourceJson;
use reconcile_core::definition::Definition;
use tui::console::Console;
use tui::style::Role;
use tui::table::{Cell, Table};

use super::{OutputFormat, connect, lookup};

/// Rendered form of a resource read.
pub enum View {
    /// Table of resources.
    Table(Table),
    /// Pretty-printed JSON ending in a newline.
    Json(String),
    /// Message shown when a table read finds no resource.
    Empty(String),
}

/// Handles the `get` command: reads resources and renders them in `output`.
///
/// # Errors
///
/// Returns an error when the resource kind is unknown, the socket cannot be
/// reached, the API rejects the read, or the output cannot be rendered.
pub(crate) async fn handle(
    socket: &Path,
    resource: &str,
    name: Option<&str>,
    output: OutputFormat,
    console: &Console,
) -> Result<()> {
    let definition = lookup(resource)?;
    let client = connect(socket).await?;
    let resources = load(&client, definition, name).await?;

    match render(definition, &resources, output, name.is_some())? {
        View::Table(table) => console.table(&table)?,
        View::Json(text) => console.write(&text)?,
        View::Empty(message) => console.line(Role::Warn, &message)?,
    }

    Ok(())
}

/// Reads one resource when `name` is set, or lists the kind otherwise.
///
/// # Errors
///
/// Returns an error when the socket cannot be reached or the API rejects the
/// read.
pub async fn load(
    client: &Client,
    definition: &Definition,
    name: Option<&str>,
) -> Result<Vec<ResourceJson>> {
    match name {
        Some(name) => client
            .get(definition.plural, name)
            .await
            .with_context(|| format!("cannot get {} {name}", definition.plural))
            .map(|resource| vec![resource]),
        None => client
            .list(definition.plural)
            .await
            .with_context(|| format!("cannot get {}", definition.plural)),
    }
}

/// Renders `resources` for `output`.
///
/// # Errors
///
/// Returns an error when the JSON document cannot be serialized.
pub fn render(
    definition: &Definition,
    resources: &[ResourceJson],
    output: OutputFormat,
    single: bool,
) -> Result<View> {
    match output {
        OutputFormat::Table if resources.is_empty() => {
            Ok(View::Empty(format!("No {} found", definition.plural)))
        }
        OutputFormat::Table => Ok(View::Table(table(definition, resources))),
        OutputFormat::Json => Ok(View::Json(format!("{}\n", json(resources, single)?))),
    }
}

fn table(definition: &Definition, resources: &[ResourceJson]) -> Table {
    let status = status_codec(definition);
    let mut headers = vec![String::from("NAME")];
    headers.extend(
        definition
            .print_columns
            .iter()
            .map(|column| column.name.to_owned()),
    );
    let headers: Vec<&str> = headers.iter().map(String::as_str).collect();
    let mut table = Table::new().header(&headers);

    for resource in resources {
        let decoded = status.and_then(|codec| codec.decode(&resource.status).ok());
        let mut cells = Vec::with_capacity(definition.print_columns.len().saturating_add(1));
        cells.push(Cell::plain(resource.name.clone()));
        for column in definition.print_columns {
            let value = match decoded.as_ref() {
                Some(status) => (column.value)(status.as_ref()).to_string(),
                None => String::from("?"),
            };
            cells.push(Cell::plain(value));
        }
        table = table.row_cells(cells);
    }

    table
}

fn status_codec(definition: &Definition) -> Option<&'static dyn StatusJson> {
    net_resource::wire::STATUSES
        .iter()
        .copied()
        .find(|codec| codec.type_id() == definition.status_type)
}

fn json(resources: &[ResourceJson], single: bool) -> Result<String> {
    match resources.first() {
        Some(resource) if single => Ok(serde_json::to_string_pretty(resource)?),
        _ => Ok(serde_json::to_string_pretty(resources)?),
    }
}
