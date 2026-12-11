//! Loading resource documents from the filesystem.

use std::path::Path;

use anyhow::{Context as _, Result};
use reconcile_core::registry::Registry;
use reconcile_store::document::Document;
use reconcile_toml::codec::Codec;

/// Default path of the static resource documents.
pub const RESOURCES_PATH: &str = "/etc/muak/resources.toml";

/// Loads and parses the resource documents stored at `path`.
///
/// A missing or whitespace-only file yields an empty document list.
///
/// # Errors
///
/// Returns an error when the file exists but cannot be read or parsed.
pub fn documents(path: &Path, registry: Registry) -> Result<Vec<Document>> {
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(anyhow::Error::new(error))
                .with_context(|| format!("reading {}", path.display()));
        }
    };

    if source.trim().is_empty() {
        return Ok(Vec::new());
    }

    Codec::new(registry, &net_resource::codec::DECODERS)
        .parse(&source)
        .with_context(|| format!("parsing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use reconcile_core::key::Kind;
    use reconcile_core::registry::Registry;

    use super::documents;

    const SOURCE: &str = concat!(
        "api_version = \"muak.dev/v1\"\n",
        "\n",
        "[[link]]\n",
        "name = \"muak-dummy0\"\n",
        "kind = \"dummy\"\n",
        "up = true\n",
        "mtu = 1500\n",
    );

    fn registry() -> Registry {
        Registry::new(net_resource::definition::DEFINITIONS)
    }

    #[test]
    fn missing_file_yields_no_documents() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resources.toml");

        // ACT
        let documents = documents(&path, registry()).unwrap();

        // ASSERT
        assert!(documents.is_empty());
    }

    #[test]
    fn whitespace_only_file_yields_no_documents() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resources.toml");
        std::fs::write(&path, " \n\t\n").unwrap();

        // ACT
        let documents = documents(&path, registry()).unwrap();

        // ASSERT
        assert!(documents.is_empty());
    }

    #[test]
    fn one_link_table_yields_one_document() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resources.toml");
        std::fs::write(&path, SOURCE).unwrap();

        // ACT
        let documents = documents(&path, registry()).unwrap();

        // ASSERT
        assert_eq!(documents.len(), 1);
        let document = documents.first().unwrap();
        assert_eq!(document.kind, Kind::new("Link"));
        assert_eq!(document.name.as_str(), "muak-dummy0");
    }

    #[test]
    fn invalid_toml_is_an_error() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("resources.toml");
        std::fs::write(&path, "not toml = [").unwrap();

        // ACT
        let result = documents(&path, registry());

        // ASSERT
        let _error = result.unwrap_err();
    }
}
