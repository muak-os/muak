//! Disk inventory and disk wipe wire types.

use serde::{Deserialize, Serialize};

/// Partition entry of a disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Partition {
    /// Partition number.
    pub number: u32,
    /// First sector of the partition.
    pub start_sector: u64,
    /// Partition size in bytes.
    pub size_bytes: u64,
    /// Partition name.
    pub name: String,
    /// Device path of the partition.
    pub path: String,
    /// Filesystem type, if detected.
    pub fstype: String,
    /// GPT partition name, if present.
    pub gpt_name: String,
    /// Mount point, if mounted.
    pub mount_point: String,
    /// Whether the partition is currently in use.
    pub in_use: bool,
}

/// Disk inventory entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    /// Kernel disk name.
    pub name: String,
    /// Device path of the disk.
    pub path: String,
    /// Disk size in bytes.
    pub size_bytes: u64,
    /// Disk model string.
    pub model: String,
    /// Whether the disk is removable.
    pub removable: bool,
    /// Whether the disk is read-only.
    pub read_only: bool,
    /// Partitions on the disk.
    pub partitions: Vec<Partition>,
    /// Disk serial number.
    pub serial: String,
    /// World-wide identifier.
    pub wwid: String,
    /// Bus path of the disk.
    pub bus_path: String,
    /// Subsystem name of the disk.
    pub subsystem: String,
    /// Whether the disk reports rotational media.
    pub rotational: bool,
    /// Whether the disk is an optical drive.
    pub cdrom: bool,
    /// Stable device symlinks.
    pub symlinks: Vec<String>,
    /// Whether the disk hosts the running system.
    pub is_system: bool,
}

/// List of detected disks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// Detected disks.
    pub disks: Vec<Info>,
}

/// Disk wipe method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Fast wipe discarding data.
    Fast,
    /// Zero fill wipe.
    Zeroes,
}

/// Request to preview or execute a disk wipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WipeRequest {
    /// Target disk path or name.
    pub disk: String,
    /// Wipe method to use.
    pub method: Method,
    /// Whether to drop the partition table after wiping.
    #[serde(default)]
    pub drop_partition: bool,
    /// Whether wiping the system disk is allowed.
    #[serde(default)]
    pub allow_system_disk: bool,
}

/// One preflight check result for a disk wipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightCheck {
    /// Check name.
    pub name: String,
    /// Whether the check passed.
    pub passed: bool,
    /// Human-readable check detail.
    pub detail: String,
}

/// Result of previewing a disk wipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WipePreview {
    /// Summary of the wipe that would run.
    pub message: String,
    /// Resolved target disk, when found.
    pub disk: Option<Info>,
    /// Preflight checks evaluated for the disk.
    pub checks: Vec<PreflightCheck>,
}

/// Result of executing a disk wipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WipeResult {
    /// Human-readable result summary.
    pub message: String,
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    use super::{
        Info, List, Method, Partition, PreflightCheck, WipePreview, WipeRequest, WipeResult,
    };

    fn roundtrip<T>(value: &T)
    where
        T: Serialize + DeserializeOwned + PartialEq + core::fmt::Debug,
    {
        let json = serde_json::to_string(value).expect("serializes value");
        let decoded: T = serde_json::from_str(&json).expect("deserializes value");
        assert_eq!(&decoded, value, "roundtrip must preserve value");
    }

    fn sample_disk() -> Info {
        Info {
            name: "nvme0n1".to_owned(),
            path: "/dev/nvme0n1".to_owned(),
            size_bytes: 1024,
            model: "model".to_owned(),
            removable: false,
            read_only: false,
            partitions: vec![Partition {
                number: 1,
                start_sector: 2048,
                size_bytes: 512,
                name: "esp".to_owned(),
                path: "/dev/nvme0n1p1".to_owned(),
                fstype: "vfat".to_owned(),
                gpt_name: "ESP".to_owned(),
                mount_point: "/boot/efi".to_owned(),
                in_use: true,
            }],
            serial: "serial".to_owned(),
            wwid: "wwid".to_owned(),
            bus_path: "/pci".to_owned(),
            subsystem: "block".to_owned(),
            rotational: false,
            cdrom: false,
            symlinks: vec!["/dev/disk/by-id/x".to_owned()],
            is_system: true,
        }
    }

    #[test]
    fn disk_types_roundtrip_with_snake_case_fields() {
        // ARRANGE
        let disk = sample_disk();
        let list = List {
            disks: vec![disk.clone()],
        };

        // ACT
        let disk_json = serde_json::to_value(&disk).expect("serializes disk");
        let list_json = serde_json::to_value(&list).expect("serializes disk list");
        let with_unknown: List = serde_json::from_value(json!({
            "disks": [{
                "name": "nvme0n1",
                "path": "/dev/nvme0n1",
                "size_bytes": 1_u64,
                "model": "m",
                "removable": false,
                "read_only": false,
                "partitions": [],
                "serial": "",
                "wwid": "",
                "bus_path": "",
                "subsystem": "",
                "rotational": false,
                "cdrom": false,
                "symlinks": [],
                "is_system": false
            }],
            "extra": 1_i32
        }))
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(
            disk_json,
            json!({
                "name": "nvme0n1",
                "path": "/dev/nvme0n1",
                "size_bytes": 1024_u64,
                "model": "model",
                "removable": false,
                "read_only": false,
                "partitions": [{
                    "number": 1_u32,
                    "start_sector": 2048_u64,
                    "size_bytes": 512_u64,
                    "name": "esp",
                    "path": "/dev/nvme0n1p1",
                    "fstype": "vfat",
                    "gpt_name": "ESP",
                    "mount_point": "/boot/efi",
                    "in_use": true
                }],
                "serial": "serial",
                "wwid": "wwid",
                "bus_path": "/pci",
                "subsystem": "block",
                "rotational": false,
                "cdrom": false,
                "symlinks": ["/dev/disk/by-id/x"],
                "is_system": true
            })
        );
        assert_eq!(list_json["disks"].as_array().map(Vec::len), Some(1));
        assert_eq!(with_unknown.disks.len(), 1);
        roundtrip(&disk);
        roundtrip(&list);
    }

    #[test]
    fn wipe_types_roundtrip_and_enforce_defaults() {
        // ARRANGE
        let request = WipeRequest {
            disk: "/dev/nvme0n1".to_owned(),
            method: Method::Zeroes,
            drop_partition: true,
            allow_system_disk: false,
        };
        let preview = WipePreview {
            message: "would wipe".to_owned(),
            disk: Some(sample_disk()),
            checks: vec![PreflightCheck {
                name: "not_system".to_owned(),
                passed: false,
                detail: "is system disk".to_owned(),
            }],
        };
        let result = WipeResult {
            message: "wiped".to_owned(),
        };

        // ACT
        let defaults: WipeRequest = serde_json::from_value(json!({
            "disk": "/dev/nvme0n1",
            "method": "fast"
        }))
        .expect("deserializes wipe defaults");
        let unknown = serde_json::from_value::<WipeRequest>(json!({
            "disk": "/dev/nvme0n1",
            "method": "fast",
            "extra": true
        }));
        let missing_method = serde_json::from_value::<WipeRequest>(json!({
            "disk": "/dev/nvme0n1"
        }));
        let request_json = serde_json::to_value(&request).expect("serializes wipe request");
        let preview_json = serde_json::to_value(&preview).expect("serializes wipe preview");
        let preview_absent: WipePreview = serde_json::from_value(json!({
            "message": "none",
            "checks": []
        }))
        .expect("accepts absent disk");
        let preview_null: WipePreview = serde_json::from_value(json!({
            "message": "none",
            "disk": null,
            "checks": [],
            "future": true
        }))
        .expect("accepts null disk and ignores unknown");

        // ASSERT
        assert_eq!(
            defaults,
            WipeRequest {
                disk: "/dev/nvme0n1".to_owned(),
                method: Method::Fast,
                drop_partition: false,
                allow_system_disk: false,
            }
        );
        assert!(unknown.is_err(), "unknown wipe field rejected");
        assert!(missing_method.is_err(), "missing wipe method rejected");
        assert_eq!(
            request_json,
            json!({
                "disk": "/dev/nvme0n1",
                "method": "zeroes",
                "drop_partition": true,
                "allow_system_disk": false
            })
        );
        assert_eq!(preview_json["disk"]["name"], json!("nvme0n1"));
        assert_eq!(preview_json["checks"][0]["passed"], json!(false));
        assert_eq!(preview_absent.disk, None);
        assert_eq!(preview_null.disk, None);
        assert_eq!(
            serde_json::to_value(Method::Fast).expect("fast"),
            json!("fast")
        );
        roundtrip(&request);
        roundtrip(&preview);
        roundtrip(&result);
    }
}
