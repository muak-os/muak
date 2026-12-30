//! Scanning of service files from a directory.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Context as _, Result};
use sandbox::probe;

use super::Definition;
use crate::socket::validate::{self, Conflict};

pub(super) fn services(dir: &Path, caps: probe::Capabilities) -> Result<Vec<Definition>> {
    let read_dir =
        std::fs::read_dir(dir).with_context(|| format!("Failed to read dir: {}", dir.display()))?;
    let mut paths = Vec::new();
    for entry in read_dir {
        let entry = entry.with_context(|| "Failed to read directory entry")?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("service") {
            paths.push(path);
        }
    }
    paths.sort();
    let mut files = Vec::with_capacity(paths.len());
    for path in &paths {
        if let Some(svc) = read_service_file(path, caps) {
            files.push(svc);
        }
    }
    reject_duplicate_paths(&mut files);

    Ok(files)
}

pub(super) fn validate(service: &Definition, caps: probe::Capabilities) -> Result<()> {
    let sandbox = service
        .sandbox
        .as_ref()
        .context("missing [sandbox] table")?;
    let policy = sandbox.policy().context("invalid [sandbox] table")?;
    policy
        .resolve(&caps)
        .context("[sandbox] policy cannot be honoured on this machine")?;

    Ok(())
}

fn read_service_file(path: &Path, caps: probe::Capabilities) -> Option<Definition> {
    let content = std::fs::read_to_string(path)
        .inspect_err(|error| {
            kmsg::warn!("Failed to read service file {}: {error}", path.display());
        })
        .ok()?;
    let svc = toml::from_str::<Definition>(&content)
        .inspect_err(|error| {
            kmsg::warn!("Malformed service file {}: {error}", path.display());
        })
        .ok()?;
    if let Err(error) = validate(&svc, caps) {
        kmsg::error!("Refusing service {}: {error:#}", svc.name);
        return None;
    }
    if let Err(error) = validate::validate(&svc.name, &svc.socket) {
        kmsg::error!(
            "Refusing service {}: invalid socket declaration: {error:#}",
            svc.name
        );
        return None;
    }

    Some(svc)
}

fn reject_duplicate_paths(files: &mut Vec<Definition>) {
    let rejected: HashSet<String> = {
        let conflicts: Vec<Conflict<'_>> = validate::conflicts(
            files
                .iter()
                .map(|svc| (svc.name.as_str(), svc.socket.as_slice())),
        );
        let mut rejected = HashSet::new();
        for conflict in conflicts {
            kmsg::error!(
                "Refusing services {}: socket path `{}` is declared by multiple services",
                conflict.services.join(", "),
                conflict.path.display()
            );
            rejected.extend(conflict.services.into_iter().map(str::to_owned));
        }
        rejected
    };
    files.retain(|svc| !rejected.contains(&svc.name));
}
