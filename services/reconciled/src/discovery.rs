//! Recursive flattened definition discovery and registry construction.

use std::fs::FileType;
use std::os::unix::fs::FileTypeExt as _;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use reconcile_core::failure::RegistryError;
use reconcile_core::registry::Registry;
use reconcile_toml::definition::parse_definition_file;

/// Loaded definitions and their combined registry.
#[derive(Debug)]
pub struct DefinitionSet {
    /// Registry built from definitions in sorted relative path order.
    pub registry: Registry,
}

/// Loads every regular `*.toml` definition file under the definitions root recursively.
///
/// # Errors
///
/// Returns an error when the root is missing or unreadable, a definition file cannot be read or
/// parsed, or the combined definitions contain duplicate kinds or alias conflicts.
pub fn load_definitions(root: &Path) -> anyhow::Result<DefinitionSet> {
    let mut files = Vec::new();
    collect_definition_files(root, Path::new(""), &mut files)?;
    files.sort_by(|left, right| left.0.cmp(&right.0));
    let mut definitions = Vec::new();
    let mut paths = Vec::new();
    for (_, path) in files {
        let source = std::fs::read_to_string(&path)
            .with_context(|| format!("failed to read definition file {}", path.display()))?;
        let definition = parse_definition_file(&source)
            .with_context(|| format!("failed to parse definition file {}", path.display()))?;
        definitions.push(definition);
        paths.push(path);
    }
    let registry = Registry::from_definitions(definitions).map_err(|error| {
        anyhow::anyhow!(
            "failed to build registry from {}: {}",
            root.display(),
            describe_registry_error(&error, &paths)
        )
    })?;

    Ok(DefinitionSet { registry })
}

fn collect_definition_files(
    directory: &Path,
    relative: &Path,
    files: &mut Vec<(PathBuf, PathBuf)>,
) -> anyhow::Result<()> {
    let entries = std::fs::read_dir(directory).with_context(|| {
        format!(
            "failed to read definitions directory {}",
            directory.display()
        )
    })?;
    for entry in entries {
        let entry =
            entry.with_context(|| format!("failed to read entry in {}", directory.display()))?;
        let file_type = entry
            .file_type()
            .with_context(|| format!("failed to read entry in {}", directory.display()))?;
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let child_relative = relative.join(&name);
        if file_type.is_dir() {
            collect_definition_files(&entry.path(), &child_relative, files)?;
            continue;
        }
        if is_regular_file(file_type) && is_toml_file(&name) {
            files.push((child_relative, entry.path()));
        }
    }

    Ok(())
}

fn is_regular_file(file_type: FileType) -> bool {
    !file_type.is_fifo()
        && !file_type.is_socket()
        && !file_type.is_block_device()
        && !file_type.is_char_device()
}

fn is_toml_file(name: &std::ffi::OsStr) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension == "toml")
}

fn describe_registry_error(error: &RegistryError, paths: &[PathBuf]) -> String {
    let mut message = error.to_string();
    for (index, path) in paths.iter().enumerate() {
        let token = format!("definition[{index}]");
        message = message.replace(&token, &path.display().to_string());
    }

    message
}
