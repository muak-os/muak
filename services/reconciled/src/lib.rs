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

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use net_resource::{LinkSpec, LinkType};
    use reconcile_core::key::{Kind, Name};
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn default_paths_match_the_daemon_contract() {
        // ARRANGE
        let expected_resources = "/run/state/resources.toml";
        let expected_socket = "/run/reconcile/reconciled.sock";

        // ACT
        let resources = DEFAULT_RESOURCES_PATH;
        let socket = DEFAULT_SOCKET_PATH;

        // ASSERT
        assert_eq!(resources, expected_resources);
        assert_eq!(socket, expected_socket);
    }

    #[test]
    fn missing_file_loads_as_empty() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("resources.toml");

        // ACT
        let documents = load_documents(&path).unwrap();

        // ASSERT
        assert!(documents.is_empty());
    }

    #[test]
    fn empty_file_loads_as_empty() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(dir.path(), "");

        // ACT
        let documents = load_documents(&path).unwrap();

        // ASSERT
        assert!(documents.is_empty());
    }

    #[test]
    fn whitespace_only_file_loads_as_empty() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(dir.path(), "  \n\t\n");

        // ACT
        let documents = load_documents(&path).unwrap();

        // ASSERT
        assert!(documents.is_empty());
    }

    #[test]
    fn api_version_without_tables_loads_as_empty() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(dir.path(), "api_version = \"muak.dev/v1\"\n");

        // ACT
        let documents = load_documents(&path).unwrap();

        // ASSERT
        assert!(documents.is_empty());
    }

    #[test]
    fn malformed_toml_reports_the_codec_parse_error() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(dir.path(), "api_version = \"muak.dev/v1\"\n[[link]\n");

        // ACT
        let error = load_documents(&path).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to parse"));
        assert!(rendered.contains(&path.display().to_string()));
        assert!(rendered.contains("parse error:"));
    }

    #[test]
    fn unknown_table_reports_the_codec_error_text() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(
            dir.path(),
            "api_version = \"muak.dev/v1\"\n[[widget]]\nname = \"wan\"\n",
        );

        // ACT
        let error = load_documents(&path).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("unknown table widget"));
        assert!(rendered.contains(&path.display().to_string()));
    }

    #[test]
    fn link_document_loads_with_expected_kind_and_spec() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(
            dir.path(),
            "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"muak-dummy0\"\ntype = \"dummy\"\nup = true\nmtu = 1500\n",
        );

        // ACT
        let documents = load_documents(&path).unwrap();

        // ASSERT
        assert_eq!(documents.len(), 1);
        assert_eq!(documents[0].kind, Kind::new("Link"));
        assert_eq!(documents[0].name, Name::new("muak-dummy0").unwrap());
        assert_eq!(
            documents[0].spec.downcast_ref::<LinkSpec>(),
            Some(&LinkSpec {
                type_: LinkType::Dummy,
                up: true,
                mtu: Some(1500),
            })
        );
    }

    #[test]
    fn invalid_link_mtu_reports_the_codec_validation_error_text() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(
            dir.path(),
            "api_version = \"muak.dev/v1\"\n\n[[link]]\nname = \"muak-dummy0\"\ntype = \"dummy\"\nmtu = 100\n",
        );

        // ACT
        let error = load_documents(&path).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("failed to parse"));
        assert!(rendered.contains("Link muak-dummy0: mtu: OutOfRange"));
    }

    #[test]
    fn missing_api_version_is_rejected() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let path = write_source(dir.path(), "[[link]]\nname = \"wan\"\n");

        // ACT
        let error = load_documents(&path).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("missing api_version"));
    }

    #[test]
    fn creates_missing_parent_with_private_permissions() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("run");
        let socket = root.join("reconciled.sock");

        // ACT
        prepare_socket(&socket).unwrap();

        // ASSERT
        assert!(!socket.exists());
        assert_eq!(mode_of(&root), 0o700);
    }

    #[test]
    fn removes_stale_file_and_keeps_private_parent_permissions() {
        // ARRANGE
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("run");
        std::fs::create_dir_all(&root).unwrap();
        let socket = root.join("reconciled.sock");
        std::fs::write(&socket, b"stale").unwrap();

        // ACT
        prepare_socket(&socket).unwrap();

        // ASSERT
        assert!(!socket.exists());
        assert_eq!(mode_of(&root), 0o700);
    }

    fn write_source(dir: &Path, source: &str) -> PathBuf {
        let path = dir.join("resources.toml");
        std::fs::write(&path, source).unwrap();

        path
    }

    fn mode_of(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }
}
