#[cfg(test)]
mod tests {
    use api::provision::{config, disks, install, update};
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

    fn sample_disk() -> disks::Info {
        disks::Info {
            name: "nvme0n1".to_owned(),
            path: "/dev/nvme0n1".to_owned(),
            size_bytes: 1024,
            model: "model".to_owned(),
            removable: false,
            read_only: false,
            partitions: vec![disks::Partition {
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
    fn install_requests_default_bools_and_reject_unknown_fields() {
        // ARRANGE
        let plan = install::PlanRequest {
            config: "cfg".to_owned(),
            force: true,
            allow_system_disk: false,
        };
        let request = install::Request {
            force: false,
            config: "cfg".to_owned(),
            csr: "csr".to_owned(),
            allow_system_disk: true,
        };

        // ACT
        let plan_defaults: install::PlanRequest =
            serde_json::from_value(json!({"config": "cfg"})).expect("deserializes plan defaults");
        let request_defaults: install::Request =
            serde_json::from_value(json!({"config": "cfg", "csr": "csr"}))
                .expect("deserializes install defaults");
        let plan_unknown = serde_json::from_value::<install::PlanRequest>(json!({
            "config": "cfg",
            "extra": 1_i32
        }));
        let request_unknown = serde_json::from_value::<install::Request>(json!({
            "config": "cfg",
            "csr": "csr",
            "extra": 1_i32
        }));
        let plan_missing = serde_json::from_value::<install::PlanRequest>(json!({}));
        let request_missing_config =
            serde_json::from_value::<install::Request>(json!({"csr": "csr"}));
        let request_missing_csr =
            serde_json::from_value::<install::Request>(json!({"config": "cfg"}));
        let plan_json = serde_json::to_value(&plan).expect("serializes plan request");
        let request_json = serde_json::to_value(&request).expect("serializes install request");

        // ASSERT
        assert_eq!(
            plan_defaults,
            install::PlanRequest {
                config: "cfg".to_owned(),
                force: false,
                allow_system_disk: false,
            }
        );
        assert_eq!(
            request_defaults,
            install::Request {
                force: false,
                config: "cfg".to_owned(),
                csr: "csr".to_owned(),
                allow_system_disk: false,
            }
        );
        assert!(plan_unknown.is_err(), "unknown plan field rejected");
        assert!(request_unknown.is_err(), "unknown install field rejected");
        assert!(plan_missing.is_err(), "missing plan config rejected");
        assert!(
            request_missing_config.is_err(),
            "missing install config rejected"
        );
        assert!(request_missing_csr.is_err(), "missing install csr rejected");
        assert_eq!(
            plan_json,
            json!({"config": "cfg", "force": true, "allow_system_disk": false})
        );
        assert_eq!(
            request_json,
            json!({
                "force": false,
                "config": "cfg",
                "csr": "csr",
                "allow_system_disk": true
            })
        );
        roundtrip(&plan);
        roundtrip(&request);
    }

    #[test]
    fn install_plan_roundtrips_and_accepts_optional_absent_or_null() {
        // ARRANGE
        let partition = install::PlannedPartition {
            disk: "nvme0n1".to_owned(),
            role: "root".to_owned(),
            name: "root".to_owned(),
            size_bytes: 100,
            fill: true,
        };
        let plan = install::Plan {
            system_disk: Some(sample_disk()),
            wipe: true,
            partitions: vec![partition.clone()],
        };
        let without_disk = install::Plan {
            system_disk: None,
            wipe: false,
            partitions: vec![],
        };

        // ACT
        let plan_json = serde_json::to_value(&plan).expect("serializes plan");
        let partition_json = serde_json::to_value(&partition).expect("serializes partition");
        let absent = serde_json::from_value::<install::Plan>(json!({
            "wipe": false,
            "partitions": []
        }))
        .expect("accepts absent system_disk");
        let null = serde_json::from_value::<install::Plan>(json!({
            "system_disk": null,
            "wipe": false,
            "partitions": []
        }))
        .expect("accepts null system_disk");
        let with_unknown: install::Plan = serde_json::from_value(json!({
            "system_disk": null,
            "wipe": false,
            "partitions": [],
            "future": true
        }))
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(
            partition_json,
            json!({
                "disk": "nvme0n1",
                "role": "root",
                "name": "root",
                "size_bytes": 100_u64,
                "fill": true
            })
        );
        assert_eq!(plan_json["wipe"], json!(true));
        assert_eq!(plan_json["system_disk"]["path"], json!("/dev/nvme0n1"));
        assert_eq!(absent, without_disk);
        assert_eq!(null, without_disk);
        assert_eq!(with_unknown, without_disk);
        roundtrip(&plan);
        roundtrip(&without_disk);
    }

    #[test]
    fn install_event_tagged_json_is_exact() {
        // ARRANGE
        let cases = [
            (
                install::Event::Message {
                    message: "working".to_owned(),
                },
                json!({"type": "message", "message": "working"}),
            ),
            (
                install::Event::Completed {
                    ca_pem: "ca".to_owned(),
                    client_cert_pem: "client".to_owned(),
                    server_name: "server".to_owned(),
                },
                json!({
                    "type": "completed",
                    "ca_pem": "ca",
                    "client_cert_pem": "client",
                    "server_name": "server"
                }),
            ),
            (
                install::Event::Failed {
                    error: api::Error::internal("boom"),
                },
                json!({
                    "type": "failed",
                    "error": {"code": "internal", "message": "boom"}
                }),
            ),
        ];

        // ACT
        for (event, expected) in cases {
            let serialized = serde_json::to_value(&event).expect("serializes install event");
            let decoded: install::Event =
                serde_json::from_value(expected.clone()).expect("deserializes install event");
            // ASSERT
            assert_eq!(serialized, expected);
            assert_eq!(decoded, event);
        }
    }

    #[test]
    fn prepare_request_defaults_and_rejects_unknown_fields() {
        // ARRANGE
        let request = update::PrepareRequest {
            version: "2.0.0".to_owned(),
            config: Some("cfg".to_owned()),
            force: true,
            offline: true,
        };

        // ACT
        let defaults: update::PrepareRequest =
            serde_json::from_value(json!({"version": "2.0.0"})).expect("deserializes defaults");
        let null_config: update::PrepareRequest =
            serde_json::from_value(json!({"version": "2.0.0", "config": null}))
                .expect("accepts null config");
        let unknown = serde_json::from_value::<update::PrepareRequest>(json!({
            "version": "2.0.0",
            "extra": 1_i32
        }));
        let missing = serde_json::from_value::<update::PrepareRequest>(json!({}));
        let request_json = serde_json::to_value(&request).expect("serializes prepare request");

        // ASSERT
        assert_eq!(
            defaults,
            update::PrepareRequest {
                version: "2.0.0".to_owned(),
                config: None,
                force: false,
                offline: false,
            }
        );
        assert_eq!(null_config.config, None);
        assert!(unknown.is_err(), "unknown prepare field rejected");
        assert!(missing.is_err(), "missing version rejected");
        assert_eq!(
            request_json,
            json!({
                "version": "2.0.0",
                "config": "cfg",
                "force": true,
                "offline": true
            })
        );
        roundtrip(&request);
    }

    #[test]
    fn prepare_event_progress_tagged_json_is_exact() {
        // ARRANGE
        let cases = [
            (
                update::PrepareEvent::Message {
                    message: "pulling".to_owned(),
                },
                json!({"type": "message", "message": "pulling"}),
            ),
            (
                update::PrepareEvent::StageStarted {
                    label: "download".to_owned(),
                },
                json!({"type": "stage_started", "label": "download"}),
            ),
            (
                update::PrepareEvent::StageCompleted {
                    label: "download".to_owned(),
                },
                json!({"type": "stage_completed", "label": "download"}),
            ),
            (
                update::PrepareEvent::Sized {
                    artifacts: 3,
                    bytes: Some(1024),
                },
                json!({"type": "sized", "artifacts": 3_u32, "bytes": 1024_u64}),
            ),
            (
                update::PrepareEvent::Sized {
                    artifacts: 3,
                    bytes: None,
                },
                json!({"type": "sized", "artifacts": 3_u32, "bytes": null}),
            ),
            (
                update::PrepareEvent::Node {
                    node: "boot".to_owned(),
                    state: update::NodeState::Started,
                },
                json!({"type": "node", "node": "boot", "state": "started"}),
            ),
            (
                update::PrepareEvent::Note {
                    node: Some("boot".to_owned()),
                    message: "detail".to_owned(),
                    detail: true,
                },
                json!({
                    "type": "note",
                    "node": "boot",
                    "message": "detail",
                    "detail": true
                }),
            ),
            (
                update::PrepareEvent::Note {
                    node: None,
                    message: "writing".to_owned(),
                    detail: false,
                },
                json!({
                    "type": "note",
                    "node": null,
                    "message": "writing",
                    "detail": false
                }),
            ),
        ];

        // ACT
        for (event, expected) in cases {
            let serialized = serde_json::to_value(&event).expect("serializes prepare event");
            let decoded: update::PrepareEvent =
                serde_json::from_value(expected.clone()).expect("deserializes prepare event");
            // ASSERT
            assert_eq!(serialized, expected);
            assert_eq!(decoded, event);
        }
    }

    #[test]
    fn prepare_event_terminal_tagged_json_is_exact() {
        // ARRANGE
        let cases = [
            (
                update::PrepareEvent::ArtifactBytes {
                    artifact_index: 0,
                    current: 42,
                },
                json!({
                    "type": "artifact_bytes",
                    "artifact_index": 0_u32,
                    "current": 42_u64
                }),
            ),
            (
                update::PrepareEvent::AlreadyCurrent {
                    message: "already".to_owned(),
                },
                json!({"type": "already_current", "message": "already"}),
            ),
            (
                update::PrepareEvent::Prepared {
                    update_id: "u-1".to_owned(),
                },
                json!({"type": "prepared", "update_id": "u-1"}),
            ),
            (
                update::PrepareEvent::Failed {
                    error: api::Error::unavailable("down"),
                },
                json!({
                    "type": "failed",
                    "error": {"code": "unavailable", "message": "down"}
                }),
            ),
        ];

        // ACT
        for (event, expected) in cases {
            let serialized = serde_json::to_value(&event).expect("serializes prepare event");
            let decoded: update::PrepareEvent =
                serde_json::from_value(expected.clone()).expect("deserializes prepare event");
            // ASSERT
            assert_eq!(serialized, expected);
            assert_eq!(decoded, event);
        }
    }

    #[test]
    fn prepare_event_accepts_optional_absent_or_null() {
        // ARRANGE
        let sized_absent = json!({"type": "sized", "artifacts": 1_u32});
        let sized_null = json!({"type": "sized", "artifacts": 1_u32, "bytes": null});
        let note_absent = json!({"type": "note", "message": "m", "detail": false});
        let note_null = json!({
            "type": "note",
            "node": null,
            "message": "m",
            "detail": false
        });

        // ACT
        let sized_a: update::PrepareEvent =
            serde_json::from_value(sized_absent).expect("sized absent bytes");
        let sized_b: update::PrepareEvent =
            serde_json::from_value(sized_null).expect("sized null bytes");
        let note_a: update::PrepareEvent =
            serde_json::from_value(note_absent).expect("note absent node");
        let note_b: update::PrepareEvent =
            serde_json::from_value(note_null).expect("note null node");

        // ASSERT
        assert_eq!(
            sized_a,
            update::PrepareEvent::Sized {
                artifacts: 1,
                bytes: None,
            }
        );
        assert_eq!(sized_a, sized_b);
        assert_eq!(
            note_a,
            update::PrepareEvent::Note {
                node: None,
                message: "m".to_owned(),
                detail: false,
            }
        );
        assert_eq!(note_a, note_b);
    }

    #[test]
    fn update_status_and_state_serde() {
        // ARRANGE
        let statuses = [
            (update::Status::Unknown, json!("unknown")),
            (update::Status::Pending, json!("pending")),
            (update::Status::Committed, json!("committed")),
            (update::Status::RolledBack, json!("rolled_back")),
        ];
        let states = [
            (update::NodeState::Unspecified, json!("unspecified")),
            (update::NodeState::Started, json!("started")),
            (update::NodeState::Completed, json!("completed")),
            (update::NodeState::Failed, json!("failed")),
        ];
        let state = update::State {
            status: update::Status::RolledBack,
            reason: Some("health failed".to_owned()),
        };

        // ACT
        for (value, expected) in statuses {
            // ASSERT
            assert_eq!(
                serde_json::to_value(value).expect("serializes status"),
                expected
            );
        }
        for (value, expected) in states {
            // ASSERT
            assert_eq!(
                serde_json::to_value(value).expect("serializes node state"),
                expected
            );
        }
        let state_json = serde_json::to_value(&state).expect("serializes update state");
        let absent: update::State = serde_json::from_value(json!({"status": "pending"}))
            .expect("deserializes absent reason");
        let null: update::State =
            serde_json::from_value(json!({"status": "pending", "reason": null}))
                .expect("deserializes null reason");
        let unknown: update::State = serde_json::from_value(json!({
            "status": "pending",
            "future": true
        }))
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(
            state_json,
            json!({"status": "rolled_back", "reason": "health failed"})
        );
        assert_eq!(
            absent,
            update::State {
                status: update::Status::Pending,
                reason: None,
            }
        );
        assert_eq!(absent, null);
        assert_eq!(unknown, absent);
        roundtrip(&state);
    }

    #[test]
    fn disk_types_roundtrip_with_snake_case_fields() {
        // ARRANGE
        let disk = sample_disk();
        let list = disks::List {
            disks: vec![disk.clone()],
        };

        // ACT
        let disk_json = serde_json::to_value(&disk).expect("serializes disk");
        let list_json = serde_json::to_value(&list).expect("serializes disk list");
        let with_unknown: disks::List = serde_json::from_value(json!({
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
        let request = disks::WipeRequest {
            disk: "/dev/nvme0n1".to_owned(),
            method: disks::Method::Zeroes,
            drop_partition: true,
            allow_system_disk: false,
        };
        let preview = disks::WipePreview {
            message: "would wipe".to_owned(),
            disk: Some(sample_disk()),
            checks: vec![disks::PreflightCheck {
                name: "not_system".to_owned(),
                passed: false,
                detail: "is system disk".to_owned(),
            }],
        };
        let result = disks::WipeResult {
            message: "wiped".to_owned(),
        };

        // ACT
        let defaults: disks::WipeRequest = serde_json::from_value(json!({
            "disk": "/dev/nvme0n1",
            "method": "fast"
        }))
        .expect("deserializes wipe defaults");
        let unknown = serde_json::from_value::<disks::WipeRequest>(json!({
            "disk": "/dev/nvme0n1",
            "method": "fast",
            "extra": true
        }));
        let missing_method = serde_json::from_value::<disks::WipeRequest>(json!({
            "disk": "/dev/nvme0n1"
        }));
        let request_json = serde_json::to_value(&request).expect("serializes wipe request");
        let preview_json = serde_json::to_value(&preview).expect("serializes wipe preview");
        let preview_absent: disks::WipePreview = serde_json::from_value(json!({
            "message": "none",
            "checks": []
        }))
        .expect("accepts absent disk");
        let preview_null: disks::WipePreview = serde_json::from_value(json!({
            "message": "none",
            "disk": null,
            "checks": [],
            "future": true
        }))
        .expect("accepts null disk and ignores unknown");

        // ASSERT
        assert_eq!(
            defaults,
            disks::WipeRequest {
                disk: "/dev/nvme0n1".to_owned(),
                method: disks::Method::Fast,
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
            serde_json::to_value(disks::Method::Fast).expect("fast"),
            json!("fast")
        );
        roundtrip(&request);
        roundtrip(&preview);
        roundtrip(&result);
    }

    #[test]
    fn config_types_roundtrip_and_ignore_unknown_fields() {
        // ARRANGE
        let document = config::Document {
            config: "key = 'value'".to_owned(),
        };
        let history_entry = config::HistoryEntry {
            timestamp: 10,
            update_id: "u-1".to_owned(),
            author: "aa:bb".to_owned(),
            change_kind: "update".to_owned(),
            reason: "rotate".to_owned(),
        };
        let history = config::History {
            entries: vec![history_entry],
        };
        let rollback_entry = config::RollbackEntry {
            update_id: "u-2".to_owned(),
            failed_version: "1.0.0".to_owned(),
            reason: "failed".to_owned(),
            rolled_back_at: 20,
        };
        let rollback = config::Rollback {
            entries: vec![rollback_entry],
        };

        // ACT
        let document_json = serde_json::to_value(&document).expect("serializes document");
        let history_json = serde_json::to_value(&history).expect("serializes history");
        let rollback_json = serde_json::to_value(&rollback).expect("serializes rollback");
        let with_unknown: config::Document = serde_json::from_value(json!({
            "config": "key = 'value'",
            "extra": 1_i32
        }))
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(document_json, json!({"config": "key = 'value'"}));
        assert_eq!(
            history_json,
            json!({
                "entries": [{
                    "timestamp": 10_i64,
                    "update_id": "u-1",
                    "author": "aa:bb",
                    "change_kind": "update",
                    "reason": "rotate"
                }]
            })
        );
        assert_eq!(
            rollback_json,
            json!({
                "entries": [{
                    "update_id": "u-2",
                    "failed_version": "1.0.0",
                    "reason": "failed",
                    "rolled_back_at": 20_i64
                }]
            })
        );
        assert_eq!(with_unknown, document);
        roundtrip(&document);
        roundtrip(&history);
        roundtrip(&rollback);
    }
}
