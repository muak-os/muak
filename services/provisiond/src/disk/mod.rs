//! Disk management utilities for partitioning and formatting.

pub(crate) mod apply;
pub(crate) mod checks;
mod constants;
mod foreign;
pub(crate) mod format;
mod gpt;
pub(crate) mod guard;
pub(crate) mod mount;
mod pattern;
pub(crate) mod roles;
mod select;
pub(crate) mod target;
pub(crate) mod validate;
pub(crate) mod wipe;

use std::path::Path;

use ::disk::document::Document;
use anyhow::{Context as _, Result};
use blockdev::inventory;
use blockdev::model::Disk;

/// Lists the disks reported by the kernel without blocking the async runtime.
pub(crate) async fn list_disks() -> Result<Vec<Disk>> {
    tokio::task::spawn_blocking(inventory::list)
        .await
        .context("disk inventory task")?
        .context("failed to read the disk inventory")
}

/// Finds the inventory record for the `role` disk at `device`.
///
/// # Errors
///
/// Returns an error when `device` is absent from the inventory.
pub(crate) fn listed<'a>(inventory: &'a [Disk], device: &str, role: &str) -> Result<&'a Disk> {
    inventory
        .iter()
        .find(|disk| disk.path() == Path::new(device))
        .with_context(|| {
            format!(
                "resolved {role} disk '{device}' is missing from the disk inventory, confirm the disk is attached and is a whole disk"
            )
        })
}

/// Loads the disk document carried by the booted image.
///
/// # Errors
///
/// Returns an error when the booted image carries no readable disk document.
pub(crate) fn load_document() -> Result<Document> {
    Document::load_from_medium().with_context(|| {
        format!(
            "failed to load the boot disk document {}",
            medium::DISK_PATH
        )
    })
}
