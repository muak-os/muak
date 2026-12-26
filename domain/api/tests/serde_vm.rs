#[cfg(test)]
mod tests {
    use api::vm;
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    fn roundtrip<T>(value: &T)
    where
        T: Serialize + DeserializeOwned + PartialEq + core::fmt::Debug,
    {
        let json = serde_json::to_string(value).expect("serializes value");
        let decoded: T = serde_json::from_str(&json).expect("deserializes value");
        assert_eq!(&decoded, value, "roundtrip must preserve value");
    }

    fn sample_config() -> vm::Config {
        vm::Config {
            name: "vm-one".to_owned(),
            cpus: 2,
            memory_mb: 512,
            kernel: "/boot/vmlinuz".to_owned(),
            initrd: "/boot/initrd".to_owned(),
            cmdline: "console=ttyS0".to_owned(),
            disks: vec![vm::Disk {
                path: "/var/lib/vms/root.img".to_owned(),
                readonly: true,
            }],
            hypervisor: vm::Hypervisor::Firecracker,
            root_disk_size_mb: 1024,
        }
    }

    fn sample_info() -> vm::Info {
        vm::Info {
            vm_id: "vm-1".to_owned(),
            name: "vm-one".to_owned(),
            state: vm::State::Running,
            config: sample_config(),
            pid: 4321,
            created_at: 100,
            started_at: 101,
            tap_device: "tap0".to_owned(),
            mac_address: "02:00:00:00:00:01".to_owned(),
            disk_usage: Some(vm::DiskUsage {
                used_bytes: 10,
                quota_bytes: 100,
                usage_percent: 10.0,
            }),
        }
    }

    #[test]
    fn vm_enums_use_snake_case_names() {
        // ARRANGE
        let hypervisors = [
            (vm::Hypervisor::Unspecified, json!("unspecified")),
            (vm::Hypervisor::Firecracker, json!("firecracker")),
            (vm::Hypervisor::CloudHypervisor, json!("cloud_hypervisor")),
            (vm::Hypervisor::Qemu, json!("qemu")),
        ];
        let states = [
            (vm::State::Unspecified, json!("unspecified")),
            (vm::State::Created, json!("created")),
            (vm::State::Starting, json!("starting")),
            (vm::State::Running, json!("running")),
            (vm::State::Stopping, json!("stopping")),
            (vm::State::Stopped, json!("stopped")),
            (vm::State::Failed, json!("failed")),
        ];

        // ACT
        for (value, expected) in hypervisors {
            // ASSERT
            assert_eq!(
                serde_json::to_value(value).expect("serializes hypervisor"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<vm::Hypervisor>(expected)
                    .expect("deserializes hypervisor"),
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
                serde_json::from_value::<vm::State>(expected).expect("deserializes state"),
                value
            );
        }
    }

    #[test]
    fn vm_disk_readonly_defaults_false_and_tolerates_unknown_keys() {
        // ARRANGE
        let disk = vm::Disk {
            path: "/img".to_owned(),
            readonly: false,
        };

        // ACT
        let omitted: vm::Disk =
            serde_json::from_value(json!({"path": "/img"})).expect("deserializes omitted readonly");
        let null_path: Result<vm::Disk, _> =
            serde_json::from_value(json!({"path": "/img", "readonly": null}));
        let with_unknown: vm::Disk = serde_json::from_value(json!({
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
        let tolerant: vm::Config = serde_json::from_value(json!({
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
        let request = vm::CreateRequest {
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
        let rejected = serde_json::from_value::<vm::CreateRequest>(json!({
            "config": nested_unknown["config"].clone(),
            "extra": 1_i32
        }));
        let accepted: vm::CreateRequest =
            serde_json::from_value(nested_unknown).expect("tolerates nested unknown keys");
        let missing_config = serde_json::from_value::<vm::CreateRequest>(json!({}));
        let request_json = serde_json::to_value(&request).expect("serializes create request");

        // ASSERT
        assert!(rejected.is_err(), "top-level unknown field rejected");
        assert_eq!(accepted.config.hypervisor, vm::Hypervisor::Qemu);
        assert!(missing_config.is_err(), "missing config rejected");
        assert_eq!(request_json["config"]["name"], json!("vm-one"));
        roundtrip(&request);
    }

    #[test]
    fn vm_info_roundtrips_and_accepts_optional_disk_usage_absent_or_null() {
        // ARRANGE
        let info = sample_info();
        let without_usage = vm::Info {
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
        let absent: vm::Info =
            serde_json::from_value(absent_input).expect("accepts absent disk_usage");
        let mut null_input = without_usage_json.clone();
        let null_object = null_input
            .as_object_mut()
            .expect("info serializes as object");
        null_object.insert("disk_usage".to_owned(), serde_json::Value::Null);
        null_object.insert("future".to_owned(), json!(true));
        let null: vm::Info = serde_json::from_value(null_input)
            .expect("accepts null disk_usage and ignores unknown");
        let with_unknown: vm::Info = serde_json::from_value({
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
        let request = vm::StopRequest { force: true };

        // ACT
        let defaults: vm::StopRequest =
            serde_json::from_value(json!({})).expect("deserializes stop defaults");
        let unknown = serde_json::from_value::<vm::StopRequest>(json!({
            "force": false,
            "extra": 1_i32
        }));
        let request_json = serde_json::to_value(&request).expect("serializes stop request");

        // ASSERT
        assert_eq!(defaults, vm::StopRequest { force: false });
        assert!(unknown.is_err(), "unknown stop field rejected");
        assert_eq!(request_json, json!({"force": true}));
        roundtrip(&request);
    }

    #[test]
    fn vm_response_types_roundtrip_and_ignore_unknown_fields() {
        // ARRANGE
        let create = vm::CreateResponse {
            vm_id: "vm-1".to_owned(),
        };
        let list = vm::List {
            vms: vec![sample_info()],
        };
        let upload = vm::UploadResponse {
            path: "/var/lib/vms/vm-1/file".to_owned(),
        };
        let serial = vm::SerialLog {
            output: "booting".to_owned(),
        };

        // ACT
        let create_json = serde_json::to_value(&create).expect("serializes create response");
        let upload_json = serde_json::to_value(&upload).expect("serializes upload response");
        let serial_json = serde_json::to_value(&serial).expect("serializes serial log");
        let list_json = serde_json::to_value(&list).expect("serializes vm list");
        let with_unknown: vm::CreateResponse = serde_json::from_value(json!({
            "vm_id": "vm-1",
            "extra": 1_i32
        }))
        .expect("ignores unknown fields");
        let list_with_unknown: vm::List = serde_json::from_value({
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
