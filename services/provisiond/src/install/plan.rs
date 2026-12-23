//! Dry-run install plan: resolved targets and planned partitions that passed preflight.

use ::disk::plan::{Plan as LayoutPlan, Size};
use anyhow::{Context as _, Result};
use blockdev::model::Disk;
use config::system;
use config::system::disk::Target;

use super::layout::plan_from_doc;
use super::preflight;
use crate::{check, disk};

/// One partition the install will place.
pub(crate) struct PlannedPartition {
    pub disk: String,
    pub role: String,
    pub name: String,
    pub size: Size,
}

/// Everything the install will resolve, create and destroy.
pub(crate) struct Plan {
    pub system: Disk,
    pub wipe: bool,
    pub partitions: Vec<PlannedPartition>,
}

/// Resolves `config` into an install plan without writing anything.
pub(crate) async fn resolve(
    config: &system::Config,
    force: bool,
    allow_system_disk: bool,
) -> Result<Plan> {
    let inventory = disk::list_disks().await?;
    let disk_target = Target::try_from(&config.disk)?;
    let targets = disk::target::resolve_with(&disk_target, &inventory)?;
    let doc = disk::load_document()?;
    let layout = plan_from_doc(&doc)?;

    let system = disk::listed(&inventory, &targets.system, "system")?.clone();

    let checked = targets.clone();
    let secureboot = config.host.secureboot;
    tokio::task::spawn_blocking(move || {
        let checks = preflight::checks(&checked, &inventory, force, allow_system_disk, secureboot)?;
        check::enforce(&checks)
    })
    .await
    .context("preflight task")??;

    Ok(Plan {
        system,
        wipe: doc.wipe(),
        partitions: partitions_for(&targets.system, &layout),
    })
}

fn partitions_for(device: &str, plan: &LayoutPlan) -> Vec<PlannedPartition> {
    plan.partitions
        .iter()
        .map(|spec| PlannedPartition {
            disk: device.to_owned(),
            role: spec
                .role
                .map_or_else(|| "foreign".to_owned(), |role| role.gpt_name().to_owned()),
            name: spec.name.clone(),
            size: spec.size,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use ::disk::layout::Layout;

    use super::*;

    #[test]
    fn partitions_carry_the_device_they_belong_to() {
        // ARRANGE
        let layout = Layout::Uefi.plan();

        // ACT
        let partitions = partitions_for("/dev/sda", &layout);

        // ASSERT
        assert!(!partitions.is_empty());
        assert!(partitions.iter().all(|part| part.disk == "/dev/sda"));
    }
}
