//! Generic runtime-defined resource daemon library.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod discovery;

use alloc::sync::Arc;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use reconcile_api::api::Api;
use reconcile_api::types::Persistence;
use reconcile_core::clock;
use reconcile_core::meta::Timestamp;
use reconcile_core::registry::Registry;
use reconcile_store::failure::PersistError;
use reconcile_store::store::Store;
use reconcile_toml::persisted::{load_snapshot, write_snapshot_atomic};
use serde_json::Value;

/// Default Unix socket path serving the resource API.
pub const DEFAULT_SOCKET_PATH: &str = "/run/reconcile/reconciled.sock";

/// Default Unix socket path serving the gRPC reconcile service.
pub const DEFAULT_GRPC_SOCKET_PATH: &str = "/run/reconcile/reconciled-grpc.sock";

/// Default root directory containing flattened resource definition files.
pub const DEFAULT_DEFINITIONS_DIR: &str = "/run/reconcile/definitions";

/// Default path of the persisted store snapshot.
pub const DEFAULT_STORE_PATH: &str = "/run/state/store.toml";

const SOCKET_ENV: &str = "MUAK_RECONCILE_SOCKET";
const GRPC_SOCKET_ENV: &str = "MUAK_RECONCILE_GRPC_SOCKET";
const DEFINITIONS_ENV: &str = "MUAK_RECONCILE_DEFINITIONS_DIR";
const STORE_ENV: &str = "MUAK_RECONCILE_STORE";

/// Paths and clock used by the reconciled daemon.
#[derive(Clone, Debug)]
pub struct Config {
    /// Unix socket path serving the resource API.
    pub socket_path: PathBuf,
    /// Unix socket path serving the gRPC reconcile service.
    pub grpc_socket_path: PathBuf,
    /// Root directory scanned recursively for flattened definition files.
    pub definitions_dir: PathBuf,
    /// Path of the persisted store snapshot file.
    pub store_path: PathBuf,
    /// Clock used to stamp resource writes.
    pub clock: fn() -> Timestamp,
}

impl Config {
    /// Builds a configuration from explicit paths with the system clock.
    #[must_use = "the configuration must be used to start the daemon"]
    pub fn new<S, G, D, R>(
        socket_path: S,
        grpc_socket_path: G,
        definitions_dir: D,
        store_path: R,
    ) -> Self
    where
        S: Into<PathBuf>,
        G: Into<PathBuf>,
        D: Into<PathBuf>,
        R: Into<PathBuf>,
    {
        Self {
            socket_path: socket_path.into(),
            grpc_socket_path: grpc_socket_path.into(),
            definitions_dir: definitions_dir.into(),
            store_path: store_path.into(),
            clock: clock::unix_now,
        }
    }

    /// Reads configuration paths from the environment, treating empty or whitespace-only values as defaults.
    #[must_use = "the configuration must be used to start the daemon"]
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Reads configuration paths from a lookup function, defaulting empty or whitespace-only values.
    #[must_use = "the configuration must be used to start the daemon"]
    pub fn from_lookup<F>(lookup: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        Self {
            socket_path: path_or_default(&lookup, SOCKET_ENV, DEFAULT_SOCKET_PATH),
            grpc_socket_path: path_or_default(&lookup, GRPC_SOCKET_ENV, DEFAULT_GRPC_SOCKET_PATH),
            definitions_dir: path_or_default(&lookup, DEFINITIONS_ENV, DEFAULT_DEFINITIONS_DIR),
            store_path: path_or_default(&lookup, STORE_ENV, DEFAULT_STORE_PATH),
            clock: clock::unix_now,
        }
    }

    /// Replaces the clock used to stamp resource writes.
    #[must_use = "the configuration must be used to start the daemon"]
    pub const fn with_clock(mut self, clock: fn() -> Timestamp) -> Self {
        self.clock = clock;

        self
    }
}

impl Default for Config {
    fn default() -> Self {
        Self::new(
            DEFAULT_SOCKET_PATH,
            DEFAULT_GRPC_SOCKET_PATH,
            DEFAULT_DEFINITIONS_DIR,
            DEFAULT_STORE_PATH,
        )
    }
}

/// Persistence adapter writing canonical snapshots atomically as TOML.
#[derive(Clone, Debug)]
pub struct TomlPersistence {
    path: PathBuf,
}

impl TomlPersistence {
    /// Builds a persistence adapter targeting `path`.
    #[must_use = "the persistence adapter must be passed to the API"]
    pub fn new<P: Into<PathBuf>>(path: P) -> Self {
        Self { path: path.into() }
    }

    /// Returns the snapshot file path.
    #[must_use = "callers need the configured path"]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Persistence for TomlPersistence {
    fn save(&self, snapshot: &Value) -> Result<(), PersistError> {
        write_snapshot_atomic(&self.path, snapshot)
            .map_err(|error| PersistError::new(error.to_string()))
    }
}

/// Creates a missing socket parent directory with mode `0700` and removes a stale socket file.
///
/// # Errors
///
/// Returns an error when the parent directory cannot be created or chmodded, or when an existing entry cannot be removed.
pub fn prepare_socket(path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && !parent.is_dir()
    {
        std::fs::create_dir_all(parent)?;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
    }

    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Loads the persisted snapshot into a store built from `registry`.
///
/// # Errors
///
/// Returns an error when the snapshot file cannot be read or restored against the registry.
pub fn load_store(registry: Registry, path: &Path) -> anyhow::Result<Store> {
    let Some(snapshot) = load_snapshot(path)
        .with_context(|| format!("failed to load resource snapshot {}", path.display()))?
    else {
        return Ok(Store::new(registry));
    };
    warn_unregistered(&registry, &snapshot);

    Store::restore(registry, &snapshot)
        .with_context(|| format!("failed to restore resource snapshot {}", path.display()))
}

/// Loads definitions and persisted state and builds the resource API service.
///
/// # Errors
///
/// Returns an error when definition discovery, snapshot loading, or store restoration fails.
pub fn build_api(config: &Config) -> anyhow::Result<Api> {
    let definitions = discovery::load_definitions(&config.definitions_dir)?;
    let store = load_store(definitions.registry, &config.store_path)?;
    let persistence = Arc::new(TomlPersistence::new(config.store_path.clone()));

    Ok(Api::new(store, persistence).with_clock(config.clock))
}

fn path_or_default<F>(lookup: &F, name: &str, default: &str) -> PathBuf
where
    F: Fn(&str) -> Option<String>,
{
    match lookup(name) {
        Some(value) if !value.trim().is_empty() => PathBuf::from(value),
        _ => PathBuf::from(default),
    }
}

fn warn_unregistered(registry: &Registry, snapshot: &Value) {
    let Some(resources) = snapshot.get("resource").and_then(Value::as_array) else {
        return;
    };
    for entry in resources {
        let Some(api_version) = entry.get("api_version").and_then(Value::as_str) else {
            continue;
        };
        let Some(kind) = entry.get("kind").and_then(Value::as_str) else {
            continue;
        };
        if registry.by_api_kind(api_version, kind).is_some() {
            continue;
        }
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("<unknown>");
        granola::kmsg::warn!("Preserving unregistered resource {api_version}/{kind} {name}");
    }
}
