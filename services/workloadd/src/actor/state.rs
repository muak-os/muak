//! VM actor state and command processing.

use core::num::NonZeroI32;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use api::vm::{Config, Disk, Info, State};
use btrfs::quota::{get_usage, set};
use btrfs::subvolume::{create, delete, list};
use mac::generate as generate_mac;
use net_runtime_tokio::Tokio;
use tokio::fs::{read_to_string, write};
use tokio::sync::mpsc;

use super::{Error, VmCommand, tap};
use crate::disk::image::{create_raw, get_path};
use crate::hypervisor::{self, DiskConfig, VmStartConfig};
use crate::persistence::VMS_DIR;
use crate::persistence::state::{DiskConfigPersisted, VmPersisted, delete_vm, load_vms, save_vm};

const DEFAULT_DISK_SIZE_MB: u64 = 1024;

#[derive(Clone)]
struct TapDevice {
    name: String,
    mac_address: String,
}

pub(super) struct VmActor {
    runtime: Tokio,
    bridge_name: String,
    vms: HashMap<String, VmEntry>,
    pending_restarts: Vec<String>,
    kvm_available: bool,
    workload_dir: PathBuf,
}

struct VmEntry {
    config: Config,
    state: State,
    pid: Option<NonZeroI32>,
    tap_device: Option<TapDevice>,
    created_at: i64,
    started_at: Option<i64>,
}

impl VmEntry {
    fn to_info(&self, vm_id: &str, workload_dir: &Path) -> Info {
        let disk_usage = get_usage(vm_id, workload_dir.to_str().unwrap_or_default())
            .ok()
            .map(|usage| to_disk_usage(&usage));

        Info {
            vm_id: vm_id.to_owned(),
            name: self.config.name.clone(),
            state: self.state,
            config: self.config.clone(),
            pid: self.pid.map_or(0, NonZeroI32::get),
            created_at: self.created_at,
            started_at: self.started_at.unwrap_or(0),
            tap_device: self
                .tap_device
                .as_ref()
                .map_or_default(|tap| tap.name.clone()),
            mac_address: self
                .tap_device
                .as_ref()
                .map_or_default(|tap| tap.mac_address.clone()),
            disk_usage,
        }
    }

    fn to_persisted(&self) -> VmPersisted {
        VmPersisted {
            name: self.config.name.clone(),
            cpus: self.config.cpus,
            memory_mb: self.config.memory_mb,
            kernel: self.config.kernel.clone(),
            initrd: self.config.initrd.clone(),
            cmdline: self.config.cmdline.clone(),
            disks: self
                .config
                .disks
                .iter()
                .map(|disk| DiskConfigPersisted {
                    path: disk.path.clone(),
                    readonly: disk.readonly,
                })
                .collect(),
            hypervisor: self.config.hypervisor.into(),
            root_disk_size_mb: self.config.root_disk_size_mb,
            state: self.state.into(),
            created_at: self.created_at,
            started_at: self.started_at,
            tap_device: self.tap_device.as_ref().map(|tap| tap.name.clone()),
            mac_address: self.tap_device.as_ref().map(|tap| tap.mac_address.clone()),
        }
    }

    fn from_persisted(persisted: VmPersisted) -> Self {
        let config = Config {
            name: persisted.name,
            cpus: persisted.cpus,
            memory_mb: persisted.memory_mb,
            kernel: persisted.kernel,
            initrd: persisted.initrd,
            cmdline: persisted.cmdline,
            disks: persisted
                .disks
                .into_iter()
                .map(|disk| Disk {
                    path: disk.path,
                    readonly: disk.readonly,
                })
                .collect(),
            hypervisor: api::vm::Hypervisor::try_from(persisted.hypervisor)
                .unwrap_or(api::vm::Hypervisor::Qemu),
            root_disk_size_mb: persisted.root_disk_size_mb,
        };

        let tap_device = match (
            persisted.tap_device.as_deref(),
            persisted.mac_address.as_deref(),
        ) {
            (Some(name), Some(mac)) => Some(TapDevice {
                name: name.to_owned(),
                mac_address: mac.to_owned(),
            }),
            _ => None,
        };

        Self {
            config,
            state: State::try_from(persisted.state).unwrap_or(State::Stopped),
            pid: None,
            tap_device,
            created_at: persisted.created_at,
            started_at: persisted.started_at,
        }
    }
}

impl VmActor {
    pub(super) fn new(
        runtime: Tokio,
        bridge_name: String,
        kvm_available: bool,
        auto_restart: bool,
        workload_dir: PathBuf,
    ) -> Self {
        let (vms, pending_restarts) = Self::load_persisted_state(auto_restart);
        Self::cleanup_orphaned_disks(&vms, &workload_dir);

        Self {
            runtime,
            bridge_name,
            vms,
            pending_restarts,
            kvm_available,
            workload_dir,
        }
    }

    fn load_persisted_state(auto_restart: bool) -> (HashMap<String, VmEntry>, Vec<String>) {
        let mut persisted: Vec<(String, VmPersisted)> =
            load_vms().unwrap_or_default().into_iter().collect();
        persisted.sort_by(|left, right| left.0.cmp(&right.0));

        let mut vms = HashMap::new();
        let mut pending_restarts = Vec::new();

        for (vm_id, persisted_vm) in persisted {
            let was_running = State::try_from(persisted_vm.state).ok() == Some(State::Running);
            let mut entry = VmEntry::from_persisted(persisted_vm);
            reset_if_running(
                &mut entry,
                was_running,
                &vm_id,
                auto_restart,
                &mut pending_restarts,
            );
            vms.insert(vm_id, entry);
        }

        (vms, pending_restarts)
    }

    fn cleanup_orphaned_disks(vms: &HashMap<String, VmEntry>, workload_dir: &Path) {
        let metadata_dir = Path::new(VMS_DIR).file_name();
        let workload_dir = workload_dir.to_str().unwrap_or_default();

        list(workload_dir)
            .unwrap_or_default()
            .into_iter()
            .filter(|name| Path::new(name).file_name() != metadata_dir)
            .filter(|vm_id| !vms.contains_key(vm_id))
            .for_each(|vm_id| delete_orphaned_disk(&vm_id, workload_dir));
    }

    pub(super) async fn run(&mut self, mut cmd_rx: mpsc::Receiver<VmCommand>) {
        self.process_pending_restarts().await;

        while let Some(cmd) = cmd_rx.recv().await {
            self.dispatch(cmd).await;
        }
    }

    async fn dispatch(&mut self, cmd: VmCommand) {
        match cmd {
            VmCommand::Create { config, reply } => {
                let _reply = reply.send(self.handle_create(config));
            }
            VmCommand::Start { vm_id, reply } => {
                let _reply = reply.send(self.handle_start(&vm_id).await);
            }
            VmCommand::Stop {
                vm_id,
                force,
                reply,
            } => {
                let _reply = reply.send(self.handle_stop(&vm_id, force).await);
            }
            VmCommand::Delete { vm_id, reply } => {
                let _reply = reply.send(self.handle_delete(&vm_id).await);
            }
            VmCommand::Get { vm_id, reply } => {
                let _reply = reply.send(self.handle_get(&vm_id));
            }
            VmCommand::List { reply } => {
                let _reply = reply.send(Ok(self.handle_list()));
            }
            VmCommand::UploadFile {
                filename,
                data,
                vm_id,
                reply,
            } => {
                let _reply = reply.send(self.handle_upload_file(&filename, &data, &vm_id).await);
            }
            VmCommand::GetSerialLog {
                vm_id,
                tail_lines,
                reply,
            } => {
                let _reply = reply.send(self.handle_get_serial_log(&vm_id, tail_lines).await);
            }
        }
    }

    async fn process_pending_restarts(&mut self) {
        for vm_id in core::mem::take(&mut self.pending_restarts) {
            self.auto_restart_vm(&vm_id).await;
        }
    }

    async fn auto_restart_vm(&mut self, vm_id: &str) {
        println!("Auto-restarting VM {vm_id}");

        if let Err(e) = self.handle_start(vm_id).await {
            eprintln!("Failed to auto-restart VM {vm_id}: {e}");
        }
    }

    fn handle_create(&mut self, config: Config) -> Result<String, Error> {
        let vm_id = uuid::Uuid::new_v4().to_string();

        println!("Creating VM {} ({})", config.name, vm_id);

        let size_mb = if config.root_disk_size_mb == 0 {
            DEFAULT_DISK_SIZE_MB
        } else {
            config.root_disk_size_mb
        };
        let size_bytes = size_mb.saturating_mul(1024 * 1024);
        let workload_dir = self.workload_dir_str();

        create(&vm_id, workload_dir)?;
        set(&vm_id, size_bytes, workload_dir)?;
        create_raw(&vm_id, size_bytes, &self.workload_dir)?;

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| i64::try_from(duration.as_secs()).unwrap_or(0));

        let mut config = config;
        if config.root_disk_size_mb == 0 {
            config.root_disk_size_mb = DEFAULT_DISK_SIZE_MB;
        }

        let entry = VmEntry {
            config,
            state: State::Created,
            pid: None,
            tap_device: None,
            created_at: now,
            started_at: None,
        };

        save_vm(&vm_id, &entry.to_persisted())?;
        self.vms.insert(vm_id.clone(), entry);

        Ok(vm_id)
    }

    async fn handle_start(&mut self, vm_id: &str) -> Result<(), Error> {
        if !self.kvm_available {
            return Err(Error::precondition(
                "KVM is not available: /dev/kvm is missing or inaccessible, cannot start VMs",
            ));
        }

        let entry = self
            .vms
            .get_mut(vm_id)
            .ok_or_else(|| Error::not_found(vm_id))?;

        if entry.state == State::Running {
            return Err(Error::conflict("VM is already running"));
        }

        println!("Starting VM {} ({})", entry.config.name, vm_id);
        entry.state = State::Starting;

        let tap_name = format!(
            "tap-{}",
            vm_id.get(..8.min(vm_id.len())).unwrap_or_default()
        );
        if let Err(error) = tap::setup(&self.runtime, &tap_name, &self.bridge_name).await {
            entry.state = State::Created;

            return Err(error.into());
        }

        let tap = TapDevice {
            name: tap_name,
            mac_address: generate_mac(vm_id).to_string(),
        };
        println!(
            "Created TAP device {} with MAC {}",
            tap.name, tap.mac_address
        );

        entry.tap_device = Some(tap.clone());

        let hypervisor = hypervisor::create(entry.config.hypervisor);
        let vm_data_dir = self.workload_dir.join(vm_id);
        let serial_log_path = vm_data_dir.join("serial.log");

        let kernel_path = resolve_boot_asset(&vm_data_dir, "kernel")?;
        let initrd_path = resolve_boot_asset(&vm_data_dir, "initrd").ok();

        let mut resolved_disks = Vec::new();
        for (disk_idx, disk) in entry.config.disks.iter().enumerate() {
            let convention_name = format!("disk{disk_idx}");
            let resolved_path = resolve_boot_asset(&vm_data_dir, &convention_name)?;
            resolved_disks.push(DiskConfig {
                path: resolved_path,
                readonly: disk.readonly,
            });
        }

        let start_config = VmStartConfig {
            vm_id: vm_id.to_owned(),
            cpus: entry.config.cpus,
            memory_mb: entry.config.memory_mb,
            kernel: kernel_path,
            initrd: initrd_path,
            cmdline: entry.config.cmdline.clone(),
            disks: resolved_disks,
            tap_device: tap.name.clone(),
            mac_address: tap.mac_address.clone(),
            serial_log_path,
            persistent_disk: Some(get_path(vm_id, &self.workload_dir)),
        };

        match hypervisor.start(&start_config).await {
            Ok(process) => {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |duration| i64::try_from(duration.as_secs()).unwrap_or(0));

                entry.pid = Some(process.pid);
                entry.state = State::Running;
                entry.started_at = Some(now);

                save_vm(vm_id, &entry.to_persisted())?;

                println!("VM {} started with PID {}", entry.config.name, process.pid);

                Ok(())
            }
            Err(e) => {
                eprintln!("Failed to start VM {}: {}", entry.config.name, e);
                reset_after_failed_start(entry, vm_id).await?;

                Err(e.into())
            }
        }
    }

    async fn handle_stop(&mut self, vm_id: &str, force: bool) -> Result<(), Error> {
        let entry = self
            .vms
            .get_mut(vm_id)
            .ok_or_else(|| Error::not_found(vm_id))?;

        if entry.state != State::Running {
            return Err(Error::conflict("VM is not running"));
        }

        println!("Stopping VM {} (force={})", entry.config.name, force);
        entry.state = State::Stopping;

        if let Some(pid) = entry.pid {
            let hypervisor = hypervisor::create(entry.config.hypervisor);
            hypervisor.stop(pid, force)?;
        }

        if let Some(tap) = entry.tap_device.take() {
            let tap_name = tap.name;
            entry.state = State::Stopped;
            entry.pid = None;
            save_vm(vm_id, &entry.to_persisted())?;
            tap::remove(&tap_name).await;

            return Ok(());
        }

        entry.state = State::Stopped;
        entry.pid = None;

        save_vm(vm_id, &entry.to_persisted())?;

        Ok(())
    }

    async fn handle_delete(&mut self, vm_id: &str) -> Result<(), Error> {
        let tap_name = self.removable_tap(vm_id)?;

        println!("Deleting VM {vm_id}");

        if let Some(name) = tap_name {
            tap::remove(&name).await;
        }

        if let Err(e) = delete(vm_id, self.workload_dir_str()) {
            eprintln!("Failed to delete disk subvolume: {e}");
        }

        if let Err(e) = delete_vm(vm_id) {
            eprintln!("Failed to delete VM state file: {e}");
        }

        self.vms.remove(vm_id);

        Ok(())
    }

    fn removable_tap(&self, vm_id: &str) -> Result<Option<String>, Error> {
        let entry = self.vms.get(vm_id).ok_or_else(|| Error::not_found(vm_id))?;

        if entry.state == State::Running {
            return Err(Error::conflict("Cannot delete running VM"));
        }

        Ok(entry.tap_device.as_ref().map(|dev| dev.name.clone()))
    }

    fn handle_get(&self, vm_id: &str) -> Result<Info, Error> {
        let entry = self.vms.get(vm_id).ok_or_else(|| Error::not_found(vm_id))?;

        Ok(entry.to_info(vm_id, &self.workload_dir))
    }

    fn handle_list(&self) -> Vec<Info> {
        self.vms
            .iter()
            .map(|(id, entry)| entry.to_info(id, &self.workload_dir))
            .collect()
    }

    async fn handle_upload_file(
        &self,
        filename: &str,
        data: &[u8],
        vm_id: &str,
    ) -> Result<String, Error> {
        let safe_filename = filename.replace(['/', '\\', '\0'], "_");

        let vm_dir = self.workload_dir.join(vm_id);
        if !vm_dir.exists() {
            return Err(Error::not_found(vm_id));
        }
        let path = vm_dir.join(&safe_filename);

        write(&path, data).await?;

        println!("Uploaded file {} ({} bytes)", path.display(), data.len());

        Ok(path.to_string_lossy().to_string())
    }

    async fn handle_get_serial_log(&self, vm_id: &str, tail_lines: i64) -> Result<String, Error> {
        self.vms.get(vm_id).ok_or_else(|| Error::not_found(vm_id))?;

        let log_path = self.workload_dir.join(vm_id).join("serial.log");

        if !log_path.exists() {
            return Ok(String::new());
        }

        let content = read_to_string(&log_path).await?;

        if tail_lines > 0 {
            let lines: Vec<&str> = content.lines().collect();
            let start = lines
                .len()
                .saturating_sub(usize::try_from(tail_lines).unwrap_or(0));

            Ok(lines.get(start..).unwrap_or_default().join("\n"))
        } else {
            Ok(content)
        }
    }

    fn workload_dir_str(&self) -> &str {
        self.workload_dir.to_str().unwrap_or_default()
    }
}

fn to_disk_usage(usage: &btrfs::quota::DiskUsage) -> api::vm::DiskUsage {
    api::vm::DiskUsage {
        used_bytes: usage.used_bytes,
        quota_bytes: usage.quota_bytes,
        usage_percent: f32::from(usage.usage_percent),
    }
}

async fn reset_after_failed_start(entry: &mut VmEntry, vm_id: &str) -> Result<(), Error> {
    let stale = entry.tap_device.take().map(|dev| dev.name);
    entry.state = State::Created;
    save_vm(vm_id, &entry.to_persisted())?;

    if let Some(name) = stale {
        tap::remove(&name).await;
    }

    Ok(())
}

fn reset_if_running(
    entry: &mut VmEntry,
    was_running: bool,
    vm_id: &str,
    auto_restart: bool,
    pending_restarts: &mut Vec<String>,
) {
    if !was_running {
        return;
    }
    entry.state = State::Stopped;
    entry.tap_device = None;

    if auto_restart {
        pending_restarts.push(vm_id.to_owned());
        println!("VM {} was running, will restart", entry.config.name);
    } else {
        println!(
            "VM {} was running, but auto-restart is disabled",
            entry.config.name
        );
    }
}

fn resolve_boot_asset(vm_data_dir: &Path, convention_name: &str) -> Result<PathBuf, Error> {
    let path = vm_data_dir.join(convention_name);

    if path.exists() {
        Ok(path)
    } else {
        Err(Error::precondition(format!(
            "{} not found: {}",
            convention_name,
            path.display()
        )))
    }
}

fn delete_orphaned_disk(vm_id: &str, workload_dir: &str) {
    kmsg::warn!(@ "workloadd", "Cleaning up orphaned disk: {}", vm_id);

    if let Err(e) = delete(vm_id, workload_dir) {
        kmsg::error!(@ "workloadd", "Failed to delete orphaned disk {}: {}", vm_id, e);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use api::vm::{DiskUsage, Hypervisor};

    use super::*;

    fn sample_config() -> Config {
        Config {
            name: "vm-one".to_owned(),
            cpus: 2,
            memory_mb: 512,
            kernel: "kernel".to_owned(),
            initrd: "initrd".to_owned(),
            cmdline: "console=ttyS0".to_owned(),
            disks: vec![Disk {
                path: "disk0".to_owned(),
                readonly: true,
            }],
            hypervisor: Hypervisor::Firecracker,
            root_disk_size_mb: 1024,
        }
    }

    fn sample_persisted() -> VmPersisted {
        VmPersisted {
            name: "vm-one".to_owned(),
            cpus: 2,
            memory_mb: 512,
            kernel: "kernel".to_owned(),
            initrd: "initrd".to_owned(),
            cmdline: "console=ttyS0".to_owned(),
            disks: vec![DiskConfigPersisted {
                path: "disk0".to_owned(),
                readonly: true,
            }],
            hypervisor: 1_i32,
            root_disk_size_mb: 1024,
            state: 3_i32,
            created_at: 100,
            started_at: Some(101),
            tap_device: Some("tap-1".to_owned()),
            mac_address: Some("02:00:00:00:00:01".to_owned()),
        }
    }

    #[test]
    fn legacy_persisted_integer_enums_load_as_typed_api_values() {
        // ARRANGE
        let persisted = sample_persisted();

        // ACT
        let entry = VmEntry::from_persisted(persisted);

        // ASSERT
        assert_eq!(entry.state, State::Running);
        assert_eq!(entry.config.hypervisor, Hypervisor::Firecracker);
    }

    #[test]
    fn persisted_roundtrip_keeps_integer_state_and_hypervisor() {
        // ARRANGE
        let entry = VmEntry {
            config: sample_config(),
            state: State::Running,
            pid: None,
            tap_device: None,
            created_at: 100,
            started_at: Some(101),
        };

        // ACT
        let persisted = entry.to_persisted();
        let persisted_state = persisted.state;
        let persisted_hypervisor = persisted.hypervisor;
        let reloaded = VmEntry::from_persisted(persisted);

        // ASSERT
        assert_eq!(persisted_state, i32::from(State::Running));
        assert_eq!(persisted_hypervisor, i32::from(Hypervisor::Firecracker));
        assert_eq!(reloaded.state, State::Running);
        assert_eq!(reloaded.config.hypervisor, Hypervisor::Firecracker);
    }

    #[test]
    fn unknown_persisted_enums_keep_loading_with_defaults() {
        // ARRANGE
        let mut persisted = sample_persisted();
        persisted.state = 99_i32;
        persisted.hypervisor = 99_i32;

        // ACT
        let entry = VmEntry::from_persisted(persisted);

        // ASSERT
        assert_eq!(entry.state, State::Stopped);
        assert_eq!(entry.config.hypervisor, Hypervisor::Qemu);
    }

    fn sample_entry() -> VmEntry {
        VmEntry {
            config: sample_config(),
            state: State::Running,
            pid: None,
            tap_device: None,
            created_at: 100,
            started_at: Some(101),
        }
    }

    #[tokio::test]
    async fn serial_log_returns_all_lines_for_zero_and_negative_tail() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let vm_dir = dir.path().join("vm-1");
        std::fs::create_dir_all(&vm_dir).expect("vm dir");
        std::fs::write(vm_dir.join("serial.log"), "line1\nline2\nline3\n").expect("serial log");
        let actor = VmActor {
            runtime: Tokio::new().expect("runtime"),
            bridge_name: "br0".to_owned(),
            vms: HashMap::from([("vm-1".to_owned(), sample_entry())]),
            pending_restarts: Vec::new(),
            kvm_available: false,
            workload_dir: dir.path().to_path_buf(),
        };

        // ACT
        let zero = actor
            .handle_get_serial_log("vm-1", 0)
            .await
            .expect("zero tail log");
        let negative = actor
            .handle_get_serial_log("vm-1", -1)
            .await
            .expect("negative tail log");

        // ASSERT
        assert_eq!(zero, "line1\nline2\nline3\n");
        assert_eq!(negative, zero);
    }

    #[test]
    fn to_disk_usage_converts_percentage_to_float() {
        // ARRANGE
        let usage = btrfs::quota::DiskUsage {
            used_bytes: 512,
            quota_bytes: 1024,
            usage_percent: 50_u16,
        };

        // ACT
        let converted = to_disk_usage(&usage);

        // ASSERT
        assert_eq!(
            converted,
            DiskUsage {
                used_bytes: 512,
                quota_bytes: 1024,
                usage_percent: 50.0,
            }
        );
    }

    #[test]
    fn vm_entry_info_uses_typed_state_and_config() {
        // ARRANGE
        let config = sample_config();
        let entry = VmEntry {
            config: config.clone(),
            state: State::Running,
            pid: None,
            tap_device: None,
            created_at: 100,
            started_at: Some(101),
        };

        // ACT
        let info = entry.to_info("vm-1", Path::new("/nonexistent-workload-dir"));

        // ASSERT
        assert_eq!(info.vm_id, "vm-1");
        assert_eq!(info.name, "vm-one");
        assert_eq!(info.state, State::Running);
        assert_eq!(info.config, config);
        assert_eq!(info.started_at, 101);
        assert!(info.disk_usage.is_none());
    }
}
