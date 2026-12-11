//! Journal routes of the resource API.

use std::sync::Mutex;

use hyper::body::Incoming;
use hyper::{Method, Response, StatusCode};
use reconcile_core::definition::Definition;
use reconcile_core::key::DEFAULT_NAMESPACE;
use reconcile_core::registry::Registry;

use super::request::{decode_segment, read_json};
use super::resource;
use super::response::{self, Body};
use crate::errors::ApiError;
use crate::wire::{JournalRecordJson, KeyJson};

// Number of records kept for a single key; older records are dropped first.
const JOURNAL_CAPACITY: usize = 256;

pub(super) async fn route<'a>(
    journal: &Mutex<Vec<JournalRecordJson>>,
    registry: Registry,
    method: &Method,
    mut segments: impl Iterator<Item = &'a str>,
    body: Incoming,
) -> Result<Response<Body>, ApiError> {
    let plural = segments.next();
    let name = segments.next();

    if segments.next().is_some() {
        return Err(ApiError::NotFound);
    }

    match (plural, name) {
        (None, None) if *method == Method::POST => append(
            journal,
            registry,
            read_json::<JournalRecordJson>(body).await?,
        ),
        (Some(plural), Some(name)) if *method == Method::GET => {
            records(journal, registry, plural, name)
        }
        _ => Err(ApiError::NotFound),
    }
}

fn append(
    journal: &Mutex<Vec<JournalRecordJson>>,
    registry: Registry,
    entry: JournalRecordJson,
) -> Result<Response<Body>, ApiError> {
    if entry.key.namespace != DEFAULT_NAMESPACE.as_str() {
        return Err(ApiError::NotFound);
    }
    let definition = definition(registry, &entry.key.kind)?;
    resource::key(definition, &entry.key.name)?;

    let mut entries = journal.lock().map_err(|_error| ApiError::Internal)?;
    if entries
        .iter()
        .filter(|record| record.key == entry.key)
        .count()
        >= JOURNAL_CAPACITY
        && let Some(index) = entries.iter().position(|record| record.key == entry.key)
    {
        entries.remove(index);
    }
    entries.push(entry);

    Ok(response::empty(StatusCode::NO_CONTENT))
}

fn records(
    journal: &Mutex<Vec<JournalRecordJson>>,
    registry: Registry,
    plural: &str,
    name: &str,
) -> Result<Response<Body>, ApiError> {
    let plural = decode_segment(plural).ok_or(ApiError::NotFound)?;
    let name = decode_segment(name).ok_or(ApiError::NotFound)?;
    let definition = resource::definition(registry, &plural)?;
    let key = KeyJson {
        namespace: DEFAULT_NAMESPACE.as_str().to_owned(),
        kind: definition.kind.as_str().to_owned(),
        name,
    };
    let entries = journal.lock().map_err(|_error| ApiError::Internal)?;
    let matched = entries
        .iter()
        .filter(|entry| entry.key == key)
        .cloned()
        .collect::<Vec<_>>();
    drop(entries);

    response::json(StatusCode::OK, &matched)
}

fn definition(registry: Registry, kind: &str) -> Result<&'static Definition, ApiError> {
    registry
        .definitions()
        .iter()
        .find(|definition| definition.kind.as_str() == kind)
        .ok_or(ApiError::NotFound)
}
