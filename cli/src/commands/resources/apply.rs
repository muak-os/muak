//! `apply` command: parse a TOML file and send its documents.

use std::path::Path;

use anyhow::{Context as _, Result};
use reconcile_api::remote::Client;
use reconcile_api::wire::DocumentJson;
use reconcile_core::registry::Registry;
use reconcile_toml::codec::Codec;
use tui::console::Console;

use super::{connect, definition};

/// Number of resources created, updated, and deleted by an apply.
#[derive(Default)]
pub struct Counts {
    /// Resources created by the apply.
    pub created: usize,
    /// Resources whose spec changed.
    pub updated: usize,
    /// Resources deleted by the apply.
    pub deleted: usize,
}

/// Handles the `apply` command: loads a TOML file and applies its documents.
///
/// # Errors
///
/// Returns an error when the file cannot be read or parsed, the socket cannot
/// be reached, or the API rejects a document.
pub(crate) async fn handle(socket: &Path, file: &Path, console: &Console) -> Result<()> {
    let documents = load(file)?;
    let client = connect(socket).await?;
    let counts = send(&client, documents).await?;

    console.success(&format!(
        "created {created}, updated {updated}, deleted {deleted}",
        created = counts.created,
        updated = counts.updated,
        deleted = counts.deleted,
    ))?;

    Ok(())
}

/// Parses the TOML file at `file` into API documents.
///
/// # Errors
///
/// Returns an error when the file cannot be read or parsed, or a document has
/// no JSON encoder.
pub fn load(file: &Path) -> Result<Vec<DocumentJson>> {
    let source =
        std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display()))?;
    let codec = Codec::new(
        Registry::new(net_resource::definition::DEFINITIONS),
        &net_resource::codec::DECODERS,
    );
    let documents = codec
        .parse(&source)
        .with_context(|| format!("cannot parse {}", file.display()))?;

    documents
        .into_iter()
        .map(|document| {
            let encoder = net_resource::wire::SPECS
                .iter()
                .copied()
                .find(|encoder| encoder.type_id() == document.spec.as_ref().type_id())
                .ok_or_else(|| {
                    anyhow::anyhow!("no JSON encoder for kind {}", document.kind.as_str())
                })?;
            let spec = encoder.encode(document.spec.as_ref())?;

            Ok(DocumentJson {
                api_version: document.api_version.as_str().to_owned(),
                kind: document.kind.as_str().to_owned(),
                name: document.name.as_str().to_owned(),
                spec,
            })
        })
        .collect()
}

/// Sends `documents` to the API, grouped by kind.
///
/// # Errors
///
/// Returns an error when a kind is unknown or the API rejects a document.
pub async fn send(client: &Client, documents: Vec<DocumentJson>) -> Result<Counts> {
    let mut groups: Vec<(&'static str, Vec<DocumentJson>)> = Vec::new();
    for document in documents {
        let plural = definition(&document.kind)
            .ok_or_else(|| anyhow::anyhow!("unknown kind: {}", document.kind))?
            .plural;
        if let Some(entry) = groups.iter_mut().find(|entry| entry.0 == plural) {
            entry.1.push(document);
        } else {
            groups.push((plural, vec![document]));
        }
    }

    let mut counts = Counts::default();
    for (plural, documents) in groups {
        let result = client
            .apply(plural, &documents)
            .await
            .with_context(|| format!("cannot apply {plural} ({} documents)", documents.len()))?;
        counts.created = counts.created.saturating_add(result.created.len());
        counts.updated = counts.updated.saturating_add(result.updated.len());
        counts.deleted = counts.deleted.saturating_add(result.deleted.len());
    }

    Ok(counts)
}
