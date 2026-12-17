//! Resource reconciliation daemon library: startup document loading, socket preparation and API construction.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod kinds;

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use anyhow::Context as _;
use reconcile_api::api::Api;
use reconcile_core::meta::Timestamp;
use reconcile_store::document::Document;
use reconcile_store::in_memory::MemoryStore;
use reconcile_store::shared::StoreHandle;
use reconcile_toml::codec::Codec;

/// Default path of the resource documents loaded at startup.
pub const DEFAULT_RESOURCES_PATH: &str = "/run/state/resources.toml";

/// Default path of the Unix socket serving the resource API.
pub const DEFAULT_SOCKET_PATH: &str = "/run/reconcile/reconciled.sock";

/// Loads and decodes the resource documents at `path`, treating a missing or blank file as empty.
///
/// # Errors
///
/// Returns an error when the file cannot be read, when it is not valid TOML, or when the codec rejects a table, field or duplicate document.
pub fn load_documents(path: &Path) -> anyhow::Result<Vec<Document>> {
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read {}", path.display()));
        }
    };
    if source.trim().is_empty() {
        return Ok(Vec::new());
    }
    let codec = Codec::new(kinds::registry(), &kinds::TOML_DECODERS);

    codec
        .parse(&source)
        .with_context(|| format!("failed to parse {}", path.display()))
}

/// Creates the parent directory of `path` with mode `0700` and removes any stale file at `path`.
///
/// # Errors
///
/// Returns an error when the parent directory cannot be created or chmodded, or when an existing file at `path` cannot be removed.
pub fn prepare_socket(path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
    }
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(error);
    }

    Ok(())
}

/// Builds the resource API from the documents at `resources`, applied once with `clock`.
///
/// # Errors
///
/// Returns an error when the documents cannot be loaded or applied to the store.
pub fn build_api(resources: &Path, clock: fn() -> Timestamp) -> anyhow::Result<Api<MemoryStore>> {
    let registry = kinds::registry();
    let documents = load_documents(resources)?;
    let store = StoreHandle::new(MemoryStore::new(registry));
    store
        .apply(&documents, clock())
        .context("failed to apply resource documents")?;

    Ok(Api::new(registry, &kinds::JSON_CODECS, store).with_clock(clock))
}
