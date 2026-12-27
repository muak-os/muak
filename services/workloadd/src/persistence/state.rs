//! Persisted VM state records.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::Path;

use anyhow::Result;
use fs_atomic_linux::{AllowOverwrite, AtomicFile};
use serde::{Deserialize, Serialize};

use super::VMS_DIR;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct VmPersisted {
    pub name: String,
    pub cpus: u32,
    pub memory_mb: u64,
    pub kernel: String,
    pub initrd: String,
    pub cmdline: String,
    pub disks: Vec<DiskConfigPersisted>,
    pub hypervisor: i32,
    pub root_disk_size_mb: u64,
    pub state: i32,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub tap_device: Option<String>,
    pub mac_address: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct DiskConfigPersisted {
    pub path: String,
    pub readonly: bool,
}

pub(crate) fn load_vms() -> Result<HashMap<String, VmPersisted>> {
    load_vms_from_dir(Path::new(VMS_DIR))
}

fn load_vms_from_dir(dir: &Path) -> Result<HashMap<String, VmPersisted>> {
    if !dir.exists() {
        return Ok(HashMap::new());
    }

    let mut vms = HashMap::new();

    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let Some(file_stem) = path.file_stem().and_then(|os_str| os_str.to_str()) else {
            continue;
        };

        match load_vm_from_path(&path) {
            Ok(vm) => {
                vms.insert(file_stem.to_owned(), vm);
            }
            Err(e) => eprintln!("Failed to load VM state {}: {}", path.display(), e),
        }
    }

    Ok(vms)
}

fn load_vm_from_path(path: &Path) -> Result<VmPersisted> {
    let content = std::fs::read_to_string(path)?;

    Ok(serde_json::from_str(&content)?)
}

pub(crate) fn save_vm(vm_id: &str, vm: &VmPersisted) -> Result<()> {
    let path = Path::new(VMS_DIR).join(format!("{vm_id}.json"));

    save_vm_to_path(&path, vm)
}

fn save_vm_to_path(path: &Path, vm: &VmPersisted) -> Result<()> {
    let json = serde_json::to_string_pretty(vm)?;
    AtomicFile::new(path, AllowOverwrite).write(|file| file.write_all(json.as_bytes()))?;

    Ok(())
}

pub(crate) fn delete_vm(vm_id: &str) -> Result<()> {
    let path = Path::new(VMS_DIR).join(format!("{vm_id}.json"));
    if path.exists() {
        std::fs::remove_file(path)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::Value;

    use super::*;

    fn legacy_vm() -> VmPersisted {
        VmPersisted {
            name: "vm-one".to_owned(),
            cpus: 2,
            memory_mb: 512,
            kernel: "kernel".to_owned(),
            initrd: "initrd".to_owned(),
            cmdline: "console=ttyS0".to_owned(),
            disks: vec![DiskConfigPersisted {
                path: "disk0".to_owned(),
                readonly: false,
            }],
            hypervisor: 1,
            root_disk_size_mb: 1024,
            state: 3,
            created_at: 100,
            started_at: Some(101),
            tap_device: Some("tap-1".to_owned()),
            mac_address: Some("02:00:00:00:00:01".to_owned()),
        }
    }

    #[test]
    fn legacy_json_with_integer_enums_loads_into_persisted_record() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let path: PathBuf = dir.path().join("vm-1.json");
        let legacy = serde_json::json!({
            "name": "vm-one",
            "cpus": 2_u32,
            "memory_mb": 512_u64,
            "kernel": "kernel",
            "initrd": "initrd",
            "cmdline": "console=ttyS0",
            "disks": [{"path": "disk0", "readonly": false}],
            "hypervisor": 1_i32,
            "root_disk_size_mb": 1024_u64,
            "state": 3_i32,
            "created_at": 100_i64,
            "started_at": 101_i64,
            "tap_device": "tap-1",
            "mac_address": "02:00:00:00:00:01"
        });
        std::fs::write(&path, serde_json::to_string(&legacy).expect("legacy json"))
            .expect("write legacy state");

        // ACT
        let vms = load_vms_from_dir(dir.path()).expect("load vms");

        // ASSERT
        let loaded = vms.get("vm-1").expect("vm loaded");
        assert_eq!(loaded.state, 3_i32);
        assert_eq!(loaded.hypervisor, 1_i32);
        assert_eq!(loaded.name, "vm-one");
    }

    #[test]
    fn save_vm_keeps_integer_state_and_hypervisor_and_roundtrips() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("vm-1.json");
        let vm = legacy_vm();

        // ACT
        save_vm_to_path(&path, &vm).expect("save vm");
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("read saved"))
                .expect("saved json");
        let loaded = load_vm_from_path(&path).expect("load vm");

        // ASSERT
        assert_eq!(saved["state"], serde_json::json!(3_i32));
        assert_eq!(saved["hypervisor"], serde_json::json!(1_i32));
        assert_eq!(loaded.state, 3_i32);
        assert_eq!(loaded.hypervisor, 1_i32);
        assert_eq!(loaded.name, vm.name);
    }
}
