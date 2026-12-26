//! Virtual machine configuration, state, and request/response wire types.

use serde::{Deserialize, Serialize};

/// Hypervisor backend for a virtual machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(i32)]
pub enum Hypervisor {
    /// Hypervisor not specified.
    Unspecified = 0,
    /// Firecracker backend.
    Firecracker = 1,
    /// Cloud Hypervisor backend.
    CloudHypervisor = 2,
    /// QEMU backend.
    Qemu = 3,
}

impl TryFrom<i32> for Hypervisor {
    type Error = i32;

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Unspecified),
            1 => Ok(Self::Firecracker),
            2 => Ok(Self::CloudHypervisor),
            3 => Ok(Self::Qemu),
            other => Err(other),
        }
    }
}

impl From<Hypervisor> for i32 {
    fn from(value: Hypervisor) -> Self {
        match value {
            Hypervisor::Unspecified => 0,
            Hypervisor::Firecracker => 1,
            Hypervisor::CloudHypervisor => 2,
            Hypervisor::Qemu => 3,
        }
    }
}

/// Lifecycle state of a virtual machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(i32)]
pub enum State {
    /// State not specified.
    Unspecified = 0,
    /// VM was created but not started.
    Created = 1,
    /// VM is starting.
    Starting = 2,
    /// VM is running.
    Running = 3,
    /// VM is stopping.
    Stopping = 4,
    /// VM is stopped.
    Stopped = 5,
    /// VM failed.
    Failed = 6,
}

impl TryFrom<i32> for State {
    type Error = i32;

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Unspecified),
            1 => Ok(Self::Created),
            2 => Ok(Self::Starting),
            3 => Ok(Self::Running),
            4 => Ok(Self::Stopping),
            5 => Ok(Self::Stopped),
            6 => Ok(Self::Failed),
            other => Err(other),
        }
    }
}

impl From<State> for i32 {
    fn from(value: State) -> Self {
        match value {
            State::Unspecified => 0,
            State::Created => 1,
            State::Starting => 2,
            State::Running => 3,
            State::Stopping => 4,
            State::Stopped => 5,
            State::Failed => 6,
        }
    }
}

/// Disk attachment for a virtual machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disk {
    /// Host path of the disk image.
    pub path: String,
    /// Whether the disk is attached read-only.
    #[serde(default)]
    pub readonly: bool,
}

/// Virtual machine configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Human-readable VM name.
    pub name: String,
    /// Number of virtual CPUs.
    pub cpus: u32,
    /// Memory size in MiB.
    pub memory_mb: u64,
    /// Kernel image path.
    pub kernel: String,
    /// Initrd image path.
    pub initrd: String,
    /// Kernel command line.
    pub cmdline: String,
    /// Attached disks.
    pub disks: Vec<Disk>,
    /// Hypervisor backend.
    pub hypervisor: Hypervisor,
    /// Root disk size in MiB.
    pub root_disk_size_mb: u64,
}

/// Disk usage summary for a virtual machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiskUsage {
    /// Used bytes.
    pub used_bytes: u64,
    /// Quota bytes.
    pub quota_bytes: u64,
    /// Usage percentage.
    pub usage_percent: f32,
}

/// Full virtual machine information.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Info {
    /// Unique VM identifier.
    pub vm_id: String,
    /// Human-readable VM name.
    pub name: String,
    /// Current lifecycle state.
    pub state: State,
    /// VM configuration.
    pub config: Config,
    /// Process identifier while running.
    pub pid: i32,
    /// Unix timestamp when the VM was created.
    pub created_at: i64,
    /// Unix timestamp when the VM last started.
    pub started_at: i64,
    /// Tap network device name.
    pub tap_device: String,
    /// MAC address assigned to the VM.
    pub mac_address: String,
    /// Optional disk usage summary.
    pub disk_usage: Option<DiskUsage>,
}

/// Request to create a virtual machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRequest {
    /// VM configuration.
    pub config: Config,
}

/// Response carrying the created VM identifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateResponse {
    /// Unique VM identifier.
    pub vm_id: String,
}

/// Marker request for starting a VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartRequest;

/// Request to stop a virtual machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StopRequest {
    /// Whether to force stop the VM.
    #[serde(default)]
    pub force: bool,
}

/// Marker request for deleting a VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteRequest;

/// Marker request for fetching a VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetRequest;

/// List of virtual machines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct List {
    /// Virtual machine entries.
    pub vms: Vec<Info>,
}

/// Response carrying the uploaded file path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadResponse {
    /// Destination path of the uploaded file.
    pub path: String,
}

/// Serial log output for a virtual machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerialLog {
    /// Serial console output text.
    pub output: String,
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    use super::{
        Config, CreateRequest, CreateResponse, DeleteRequest, Disk, DiskUsage, GetRequest,
        Hypervisor, Info, List, SerialLog, StartRequest, State, StopRequest, UploadResponse,
    };

    fn roundtrip<T>(value: &T)
    where
        T: Serialize + DeserializeOwned + PartialEq + core::fmt::Debug,
    {
        let json = serde_json::to_string(value).expect("serializes value");
        let decoded: T = serde_json::from_str(&json).expect("deserializes value");
        assert_eq!(&decoded, value, "roundtrip must preserve value");
    }

    fn sample_config() -> Config {
        Config {
            name: "vm-one".to_owned(),
            cpus: 2,
            memory_mb: 512,
            kernel: "/boot/vmlinuz".to_owned(),
            initrd: "/boot/initrd".to_owned(),
            cmdline: "console=ttyS0".to_owned(),
            disks: vec![Disk {
                path: "/var/lib/vms/root.img".to_owned(),
                readonly: true,
            }],
            hypervisor: Hypervisor::Firecracker,
            root_disk_size_mb: 1024,
        }
    }

    fn sample_info() -> Info {
        Info {
            vm_id: "vm-1".to_owned(),
            name: "vm-one".to_owned(),
            state: State::Running,
            config: sample_config(),
            pid: 4321,
            created_at: 100,
            started_at: 101,
            tap_device: "tap0".to_owned(),
            mac_address: "02:00:00:00:00:01".to_owned(),
            disk_usage: Some(DiskUsage {
                used_bytes: 10,
                quota_bytes: 100,
                usage_percent: 10.0,
            }),
        }
    }

    #[test]
    fn vm_hypervisor_discriminants_match_legacy_proto_values() {
        // ARRANGE
        let cases = [
            (Hypervisor::Unspecified, 0_i32),
            (Hypervisor::Firecracker, 1_i32),
            (Hypervisor::CloudHypervisor, 2_i32),
            (Hypervisor::Qemu, 3_i32),
        ];

        // ACT
        for (value, expected) in cases {
            let converted: i32 = value.into();
            let parsed = Hypervisor::try_from(expected);
            // ASSERT
            assert_eq!(converted, expected);
            assert_eq!(parsed, Ok(value));
        }
        assert_eq!(Hypervisor::try_from(4_i32), Err(4_i32));
        assert_eq!(Hypervisor::try_from(-1_i32), Err(-1_i32));
    }

    #[test]
    fn vm_state_discriminants_match_legacy_proto_values() {
        // ARRANGE
        let cases = [
            (State::Unspecified, 0_i32),
            (State::Created, 1_i32),
            (State::Starting, 2_i32),
            (State::Running, 3_i32),
            (State::Stopping, 4_i32),
            (State::Stopped, 5_i32),
            (State::Failed, 6_i32),
        ];

        // ACT
        for (value, expected) in cases {
            let converted: i32 = value.into();
            let parsed = State::try_from(expected);
            // ASSERT
            assert_eq!(converted, expected);
            assert_eq!(parsed, Ok(value));
        }
        assert_eq!(State::try_from(7_i32), Err(7_i32));
        assert_eq!(State::try_from(-1_i32), Err(-1_i32));
    }

    #[test]
    fn marker_request_types_serialize_as_empty_markers() {
        // ARRANGE
        fn assert_marker<T: Clone + PartialEq + Serialize + DeserializeOwned>() {}
        assert_marker::<StartRequest>();
        assert_marker::<DeleteRequest>();
        assert_marker::<GetRequest>();
        let start = StartRequest;
        let delete = DeleteRequest;
        let get = GetRequest;

        // ACT
        let start_json = serde_json::to_string(&start).expect("serializes start marker");
        let delete_json = serde_json::to_string(&delete).expect("serializes delete marker");
        let get_json = serde_json::to_string(&get).expect("serializes get marker");
        let roundtrip: StartRequest =
            serde_json::from_str("null").expect("deserializes start marker");

        // ASSERT
        assert_eq!(start_json, "null");
        assert_eq!(delete_json, "null");
        assert_eq!(get_json, "null");
        assert_eq!(roundtrip, start);
    }

    #[test]
    fn vm_enums_use_snake_case_names() {
        // ARRANGE
        let hypervisors = [
            (Hypervisor::Unspecified, json!("unspecified")),
            (Hypervisor::Firecracker, json!("firecracker")),
            (Hypervisor::CloudHypervisor, json!("cloud_hypervisor")),
            (Hypervisor::Qemu, json!("qemu")),
        ];
        let states = [
            (State::Unspecified, json!("unspecified")),
            (State::Created, json!("created")),
            (State::Starting, json!("starting")),
            (State::Running, json!("running")),
            (State::Stopping, json!("stopping")),
            (State::Stopped, json!("stopped")),
            (State::Failed, json!("failed")),
        ];

        // ACT
        for (value, expected) in hypervisors {
            // ASSERT
            assert_eq!(
                serde_json::to_value(value).expect("serializes hypervisor"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<Hypervisor>(expected).expect("deserializes hypervisor"),
                value
            );
        }
        for (value, expected) in states {
            // ASSERT
            assert_eq!(
                serde_json::to_value(value).expect("serializes state"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<State>(expected).expect("deserializes state"),
                value
            );
        }
    }

    #[test]
    fn vm_disk_readonly_defaults_false_and_tolerates_unknown_keys() {
        // ARRANGE
        let disk = Disk {
            path: "/img".to_owned(),
            readonly: false,
        };

        // ACT
        let omitted: Disk =
            serde_json::from_value(json!({"path": "/img"})).expect("deserializes omitted readonly");
        let null_path: Result<Disk, _> =
            serde_json::from_value(json!({"path": "/img", "readonly": null}));
        let with_unknown: Disk = serde_json::from_value(json!({
            "path": "/img",
            "readonly": true,
            "future": 1_i32
        }))
        .expect("tolerates unknown disk key");
        let disk_json = serde_json::to_value(&disk).expect("serializes disk");

        // ASSERT
        assert_eq!(omitted, disk);
        assert!(null_path.is_err(), "null readonly must be rejected");
        assert!(with_unknown.readonly);
        assert_eq!(disk_json, json!({"path": "/img", "readonly": false}));
        roundtrip(&disk);
    }

    #[test]
    fn vm_config_roundtrips_and_tolerates_nested_unknown_keys() {
        // ARRANGE
        let config = sample_config();

        // ACT
        let config_json = serde_json::to_value(&config).expect("serializes config");
        let tolerant: Config = serde_json::from_value(json!({
            "name": "vm-one",
            "cpus": 2_u32,
            "memory_mb": 512_u64,
            "kernel": "/boot/vmlinuz",
            "initrd": "/boot/initrd",
            "cmdline": "console=ttyS0",
            "disks": [{"path": "/var/lib/vms/root.img", "readonly": true, "future_disk": true}],
            "hypervisor": "firecracker",
            "root_disk_size_mb": 1024_u64,
            "future_config": "ignored"
        }))
        .expect("tolerates unknown nested config keys");

        // ASSERT
        assert_eq!(
            config_json,
            json!({
                "name": "vm-one",
                "cpus": 2_u32,
                "memory_mb": 512_u64,
                "kernel": "/boot/vmlinuz",
                "initrd": "/boot/initrd",
                "cmdline": "console=ttyS0",
                "disks": [{"path": "/var/lib/vms/root.img", "readonly": true}],
                "hypervisor": "firecracker",
                "root_disk_size_mb": 1024_u64
            })
        );
        assert_eq!(tolerant, config);
        roundtrip(&config);
    }

    #[test]
    fn vm_create_request_denies_top_level_unknown_but_tolerates_nested_config() {
        // ARRANGE
        let request = CreateRequest {
            config: sample_config(),
        };
        let nested_unknown = json!({
            "config": {
                "name": "vm-one",
                "cpus": 2_u32,
                "memory_mb": 512_u64,
                "kernel": "/boot/vmlinuz",
                "initrd": "/boot/initrd",
                "cmdline": "console=ttyS0",
                "disks": [{"path": "/img", "future": 1_i32}],
                "hypervisor": "qemu",
                "root_disk_size_mb": 1_u64,
                "future": true
            }
        });

        // ACT
        let rejected = serde_json::from_value::<CreateRequest>(json!({
            "config": nested_unknown["config"].clone(),
            "extra": 1_i32
        }));
        let accepted: CreateRequest =
            serde_json::from_value(nested_unknown).expect("tolerates nested unknown keys");
        let missing_config = serde_json::from_value::<CreateRequest>(json!({}));
        let request_json = serde_json::to_value(&request).expect("serializes create request");

        // ASSERT
        assert!(rejected.is_err(), "top-level unknown field rejected");
        assert_eq!(accepted.config.hypervisor, Hypervisor::Qemu);
        assert!(missing_config.is_err(), "missing config rejected");
        assert_eq!(request_json["config"]["name"], json!("vm-one"));
        roundtrip(&request);
    }

    #[test]
    fn vm_info_roundtrips_and_accepts_optional_disk_usage_absent_or_null() {
        // ARRANGE
        let info = sample_info();
        let without_usage = Info {
            disk_usage: None,
            ..info.clone()
        };

        // ACT
        let info_json = serde_json::to_value(&info).expect("serializes vm info");
        let without_usage_json = serde_json::to_value(&without_usage).expect("serializes vm info");
        let mut absent_input = info_json.clone();
        absent_input
            .as_object_mut()
            .expect("info serializes as object")
            .remove("disk_usage");
        let absent: Info = serde_json::from_value(absent_input).expect("accepts absent disk_usage");
        let mut null_input = without_usage_json.clone();
        let null_object = null_input
            .as_object_mut()
            .expect("info serializes as object");
        null_object.insert("disk_usage".to_owned(), serde_json::Value::Null);
        null_object.insert("future".to_owned(), json!(true));
        let null: Info = serde_json::from_value(null_input)
            .expect("accepts null disk_usage and ignores unknown");
        let with_unknown: Info = serde_json::from_value({
            let mut value = info_json.clone();
            value["extra"] = json!("ignored");
            value
        })
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(
            info_json["disk_usage"]["usage_percent"].as_f64(),
            Some(10.0_f64)
        );
        assert_eq!(without_usage_json["disk_usage"], json!(null));
        assert_eq!(absent, without_usage);
        assert_eq!(null, without_usage);
        assert_eq!(with_unknown, info);
        roundtrip(&info);
        roundtrip(&without_usage);
    }

    #[test]
    fn vm_stop_request_defaults_and_rejects_unknown_fields() {
        // ARRANGE
        let request = StopRequest { force: true };

        // ACT
        let defaults: StopRequest =
            serde_json::from_value(json!({})).expect("deserializes stop defaults");
        let unknown = serde_json::from_value::<StopRequest>(json!({
            "force": false,
            "extra": 1_i32
        }));
        let request_json = serde_json::to_value(&request).expect("serializes stop request");

        // ASSERT
        assert_eq!(defaults, StopRequest { force: false });
        assert!(unknown.is_err(), "unknown stop field rejected");
        assert_eq!(request_json, json!({"force": true}));
        roundtrip(&request);
    }

    #[test]
    fn vm_response_types_roundtrip_and_ignore_unknown_fields() {
        // ARRANGE
        let create = CreateResponse {
            vm_id: "vm-1".to_owned(),
        };
        let list = List {
            vms: vec![sample_info()],
        };
        let upload = UploadResponse {
            path: "/var/lib/vms/vm-1/file".to_owned(),
        };
        let serial = SerialLog {
            output: "booting".to_owned(),
        };

        // ACT
        let create_json = serde_json::to_value(&create).expect("serializes create response");
        let upload_json = serde_json::to_value(&upload).expect("serializes upload response");
        let serial_json = serde_json::to_value(&serial).expect("serializes serial log");
        let list_json = serde_json::to_value(&list).expect("serializes vm list");
        let with_unknown: CreateResponse = serde_json::from_value(json!({
            "vm_id": "vm-1",
            "extra": 1_i32
        }))
        .expect("ignores unknown fields");
        let list_with_unknown: List = serde_json::from_value({
            let mut value = list_json.clone();
            value["extra"] = json!(true);
            value
        })
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(create_json, json!({"vm_id": "vm-1"}));
        assert_eq!(upload_json, json!({"path": "/var/lib/vms/vm-1/file"}));
        assert_eq!(serial_json, json!({"output": "booting"}));
        assert_eq!(list_json["vms"].as_array().map(Vec::len), Some(1));
        assert_eq!(with_unknown, create);
        assert_eq!(list_with_unknown.vms.len(), 1);
        roundtrip(&create);
        roundtrip(&list);
        roundtrip(&upload);
        roundtrip(&serial);
    }
}
