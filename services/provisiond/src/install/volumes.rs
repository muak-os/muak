//! Volume pipeline: partitioning, LUKS formatting, mapping and btrfs creation.

use ::disk::role::Role;
use anyhow::{Context as _, Result};
use tokio::sync::mpsc;
use volume::{fs, luks};

use super::layout::plan_from_doc;
use super::send_progress;
use crate::disk;
use crate::ipc::proto::provision::InstallProgress;

pub(super) struct PartitionInfo {
    pub(super) efi: String,
    pub(super) efi_size: u64,
    pub(super) state: String,
    pub(super) ephemeral: String,
}

pub(super) struct Mapped {
    pub(super) state: String,
    pub(super) ephemeral: String,
}

pub(super) async fn partition(
    targets: &disk::target::Targets,
    progress: &mpsc::Sender<InstallProgress>,
) -> Result<PartitionInfo> {
    send_progress(progress, &format!("Partitioning {}", targets.system)).await;

    let system = targets.system.clone();

    tokio::task::spawn_blocking(move || partition_blocking(&system)).await?
}

pub(super) async fn format_luks(
    partitions: &PartitionInfo,
    luks_key: &[u8],
    progress: &mpsc::Sender<InstallProgress>,
) -> Result<()> {
    send_progress(progress, "Formatting partitions...").await;

    disk::format::efi(&partitions.efi, partitions.efi_size)?;

    let (state_result, ephemeral_result) = tokio::join!(
        luks_format(&partitions.state, luks_key, Role::State),
        luks_format(&partitions.ephemeral, luks_key, Role::Ephemeral),
    );

    state_result?;
    ephemeral_result?;

    Ok(())
}

pub(super) async fn open_luks(partitions: &PartitionInfo, luks_key: &[u8]) -> Result<Mapped> {
    let (state_result, ephemeral_result) = tokio::join!(
        luks_open(&partitions.state, luks_key, Role::State),
        luks_open(&partitions.ephemeral, luks_key, Role::Ephemeral),
    );

    state_result?;
    ephemeral_result?;

    Ok(Mapped {
        state: luks::mapper_path(Role::State)?,
        ephemeral: luks::mapper_path(Role::Ephemeral)?,
    })
}

pub(super) async fn format_btrfs(mapped: &Mapped) -> Result<()> {
    let (state_result, ephemeral_result) = tokio::join!(
        btrfs_format(&mapped.state, Role::State),
        btrfs_format(&mapped.ephemeral, Role::Ephemeral),
    );

    state_result?;
    ephemeral_result?;

    Ok(())
}

pub(super) fn close_luks() -> Result<()> {
    luks::close_all().context("Failed to close the LUKS mappings")
}

fn partition_blocking(system_disk: &str) -> Result<PartitionInfo> {
    let doc = disk::load_document()?;
    let plan = plan_from_doc(&doc)?;

    disk::validate::fits_plan(system_disk, &plan)?;

    let system = disk::apply::plan(system_disk, &plan)?;
    let esp = system.role(Role::Esp)?;
    let efi = esp.device.clone();
    let efi_size = esp.size_bytes;
    let state = system.role(Role::State)?.device.clone();
    let ephemeral = system.role(Role::Ephemeral)?.device.clone();

    Ok(PartitionInfo {
        efi,
        efi_size,
        state,
        ephemeral,
    })
}

async fn luks_format(device: &str, luks_key: &[u8], role: Role) -> Result<()> {
    let device = device.to_owned();
    let luks_key = luks_key.to_vec();

    flatten_join_result(tokio::task::spawn_blocking(move || {
        luks::format(role, &device, &luks_key)
            .with_context(|| format!("LUKS format of the {role:?} partition {device}"))
    }))
    .await
}

async fn luks_open(device: &str, luks_key: &[u8], role: Role) -> Result<()> {
    let device = device.to_owned();
    let luks_key = luks_key.to_vec();

    flatten_join_result(tokio::task::spawn_blocking(move || {
        luks::open(role, &device, &luks_key)
            .with_context(|| format!("LUKS open of the {role:?} partition {device}"))
    }))
    .await
}

async fn btrfs_format(device: &str, role: Role) -> Result<()> {
    let device = device.to_owned();

    flatten_join_result(tokio::task::spawn_blocking(move || {
        fs::format(role, &device).with_context(|| format!("btrfs format of {device}"))
    }))
    .await
}

async fn flatten_join_result<T>(handle: tokio::task::JoinHandle<Result<T>>) -> Result<T> {
    handle
        .await
        .map_err(|e| anyhow::anyhow!("Task panicked: {e}"))?
}
