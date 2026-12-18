//! Extension directory discovery, metadata validation, and registry construction.

use alloc::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use reconcile_core::definition::Definition;
use reconcile_core::registry::Registry;
use reconcile_toml::definition::parse_definition_file;
use reconcile_toml::manifest::{ExtensionMetadata, parse_extension_file, parse_kind_spec};

/// Loaded extensions and their combined registry.
#[derive(Debug)]
pub struct ExtensionSet {
    /// Registry built from definitions in sorted extension order.
    pub registry: Registry,
    /// Extension metadata in sorted extension directory order.
    pub metadata: Vec<ExtensionMetadata>,
}

/// Loads and validates every real immediate subdirectory under `root`, skipping symlinks and files.
///
/// # Errors
///
/// Returns an error when the directory cannot be read or is missing, an extension file is missing
/// or invalid, metadata names or bindings disagree, or ownership or registry conflicts are found.
pub fn load_extensions(root: &Path) -> anyhow::Result<ExtensionSet> {
    let mut entries = read_entries(root)?;
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let mut definitions = Vec::new();
    let mut metadata = Vec::new();
    for (name, directory) in entries {
        let (extension, extension_definitions) = load_extension(&directory, &name)?;
        definitions.extend(extension_definitions);
        metadata.push(extension);
    }
    validate_ownership(&metadata)?;
    let registry = Registry::from_definitions(definitions)
        .with_context(|| format!("failed to build registry from {}", root.display()))?;

    Ok(ExtensionSet { registry, metadata })
}

fn read_entries(root: &Path) -> anyhow::Result<Vec<(String, PathBuf)>> {
    let directory = std::fs::read_dir(root)
        .with_context(|| format!("failed to read extensions directory {}", root.display()))?;
    let mut entries = Vec::new();
    for entry in directory {
        let entry = entry.with_context(|| format!("failed to read entry in {}", root.display()))?;
        let file_type = entry
            .file_type()
            .with_context(|| format!("failed to read entry in {}", root.display()))?;
        if !file_type.is_dir() {
            continue;
        }
        let path = entry.path();
        let Some(name) = entry.file_name().into_string().ok() else {
            anyhow::bail!(
                "extension directory name in {} is not valid UTF-8",
                root.display()
            );
        };
        entries.push((name, path));
    }

    Ok(entries)
}

fn load_extension(
    directory: &Path,
    name: &str,
) -> anyhow::Result<(ExtensionMetadata, Vec<Definition>)> {
    let definition_path = directory.join("definition.toml");
    let metadata_path = directory.join("extension.toml");
    let definition_source = std::fs::read_to_string(&definition_path)
        .with_context(|| format!("failed to read {}", definition_path.display()))?;
    let metadata_source = std::fs::read_to_string(&metadata_path)
        .with_context(|| format!("failed to read {}", metadata_path.display()))?;
    let definitions = parse_definition_file(&definition_source)
        .with_context(|| format!("failed to parse {}", definition_path.display()))?;
    let metadata = parse_extension_file(&metadata_source)
        .with_context(|| format!("failed to parse {}", metadata_path.display()))?;
    if metadata.name != name {
        anyhow::bail!(
            "extension metadata name `{}` does not match directory name `{name}` in {}",
            metadata.name,
            directory.display()
        );
    }
    metadata
        .validate_bindings(&definitions)
        .with_context(|| format!("invalid kind bindings in {}", metadata_path.display()))?;

    Ok((metadata, definitions))
}

fn validate_ownership(extensions: &[ExtensionMetadata]) -> anyhow::Result<()> {
    let mut controllers = BTreeMap::new();
    let mut executors = BTreeMap::new();
    for extension in extensions {
        claim(
            &mut controllers,
            &extension.name,
            &extension.controller.kinds,
            "controller",
        )?;
        claim(
            &mut executors,
            &extension.name,
            &extension.executor.kinds,
            "executor",
        )?;
    }

    Ok(())
}

fn claim(
    owners: &mut BTreeMap<(String, String), String>,
    extension: &str,
    kinds: &[String],
    role: &str,
) -> anyhow::Result<()> {
    for spec in kinds {
        let (api_version, kind) = parse_kind_spec(spec)
            .with_context(|| format!("invalid {role} kind `{spec}` in extension `{extension}`"))?;
        let key = (String::from(api_version), String::from(kind));
        if let Some(prior) = owners.get(&key) {
            anyhow::bail!(
                "{role} ownership conflict for kind `{api_version}/{kind}` between extensions `{prior}` and `{extension}`"
            );
        }
        owners.insert(key, String::from(extension));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use reconcile_toml::manifest::{ExtensionMetadata, Role};

    use super::validate_ownership;

    fn role(kinds: &[&str]) -> Role {
        Role {
            name: String::from("role"),
            binary: String::from("/bin/role"),
            service: String::from("role.service"),
            kinds: kinds.iter().map(|kind| String::from(*kind)).collect(),
        }
    }

    #[test]
    fn rejects_executor_ownership_conflict() {
        // ARRANGE
        let first = ExtensionMetadata {
            api_version: String::from("muak.dev/v1"),
            name: String::from("alpha"),
            controller: role(&["a.muak.dev/v1/A"]),
            executor: role(&["a.muak.dev/v1/A"]),
        };
        let second = ExtensionMetadata {
            api_version: String::from("muak.dev/v1"),
            name: String::from("beta"),
            controller: role(&["a.muak.dev/v1/B"]),
            executor: role(&["a.muak.dev/v1/A"]),
        };

        // ACT
        let error = validate_ownership(&[first, second]).unwrap_err();
        let rendered = format!("{error:#}");

        // ASSERT
        assert!(rendered.contains("executor ownership conflict"));
        assert!(rendered.contains("a.muak.dev/v1/A"));
        assert!(rendered.contains("`alpha`"));
        assert!(rendered.contains("`beta`"));
    }
}
