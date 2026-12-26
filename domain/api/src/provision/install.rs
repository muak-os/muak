//! Install planning, install request, and install stream event types.

use serde::{Deserialize, Serialize};

/// One partition planned during install preflight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedPartition {
    /// Target disk name.
    pub disk: String,
    /// Partition role.
    pub role: String,
    /// Partition name.
    pub name: String,
    /// Partition size in bytes.
    pub size_bytes: u64,
    /// Whether the partition fills the remaining disk space.
    pub fill: bool,
}

/// Install plan returned by preflight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// Resolved system disk, when detected.
    pub system_disk: Option<super::disks::Info>,
    /// Whether install will wipe the system disk.
    pub wipe: bool,
    /// Planned partitions.
    pub partitions: Vec<PlannedPartition>,
}

/// Request to plan an install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanRequest {
    /// Configuration text.
    pub config: String,
    /// Whether to force planning despite warnings.
    #[serde(default)]
    pub force: bool,
    /// Whether the system disk may be modified.
    #[serde(default)]
    pub allow_system_disk: bool,
}

/// Request to execute an install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Whether to force install despite warnings.
    #[serde(default)]
    pub force: bool,
    /// Configuration text.
    pub config: String,
    /// PEM-encoded certificate signing request.
    pub csr: String,
    /// Whether the system disk may be modified.
    #[serde(default)]
    pub allow_system_disk: bool,
}

/// Event emitted on the install progress stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// Human-readable progress message.
    Message {
        /// Progress message text.
        message: String,
    },
    /// Install completed with issued credentials.
    Completed {
        /// PEM-encoded CA certificate.
        ca_pem: String,
        /// PEM-encoded client certificate.
        client_cert_pem: String,
        /// Server name covered by the certificates.
        server_name: String,
    },
    /// Install failed.
    Failed {
        /// Structured failure error.
        error: crate::error::ApiError,
    },
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    use super::{Event, Plan, PlanRequest, PlannedPartition, Request};
    use crate::error::ApiError;
    use crate::provision::disks::{Info, Partition};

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
    fn install_requests_default_bools_and_reject_unknown_fields() {
        // ARRANGE
        let plan = PlanRequest {
            config: "cfg".to_owned(),
            force: true,
            allow_system_disk: false,
        };
        let request = Request {
            force: false,
            config: "cfg".to_owned(),
            csr: "csr".to_owned(),
            allow_system_disk: true,
        };

        // ACT
        let plan_defaults: PlanRequest =
            serde_json::from_value(json!({"config": "cfg"})).expect("deserializes plan defaults");
        let request_defaults: Request =
            serde_json::from_value(json!({"config": "cfg", "csr": "csr"}))
                .expect("deserializes install defaults");
        let plan_unknown = serde_json::from_value::<PlanRequest>(json!({
            "config": "cfg",
            "extra": 1_i32
        }));
        let request_unknown = serde_json::from_value::<Request>(json!({
            "config": "cfg",
            "csr": "csr",
            "extra": 1_i32
        }));
        let plan_missing = serde_json::from_value::<PlanRequest>(json!({}));
        let request_missing_config = serde_json::from_value::<Request>(json!({"csr": "csr"}));
        let request_missing_csr = serde_json::from_value::<Request>(json!({"config": "cfg"}));
        let plan_json = serde_json::to_value(&plan).expect("serializes plan request");
        let request_json = serde_json::to_value(&request).expect("serializes install request");

        // ASSERT
        assert_eq!(
            plan_defaults,
            PlanRequest {
                config: "cfg".to_owned(),
                force: false,
                allow_system_disk: false,
            }
        );
        assert_eq!(
            request_defaults,
            Request {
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
        let partition = PlannedPartition {
            disk: "nvme0n1".to_owned(),
            role: "root".to_owned(),
            name: "root".to_owned(),
            size_bytes: 100,
            fill: true,
        };
        let plan = Plan {
            system_disk: Some(sample_disk()),
            wipe: true,
            partitions: vec![partition.clone()],
        };
        let without_disk = Plan {
            system_disk: None,
            wipe: false,
            partitions: vec![],
        };

        // ACT
        let plan_json = serde_json::to_value(&plan).expect("serializes plan");
        let partition_json = serde_json::to_value(&partition).expect("serializes partition");
        let absent = serde_json::from_value::<Plan>(json!({
            "wipe": false,
            "partitions": []
        }))
        .expect("accepts absent system_disk");
        let null = serde_json::from_value::<Plan>(json!({
            "system_disk": null,
            "wipe": false,
            "partitions": []
        }))
        .expect("accepts null system_disk");
        let with_unknown: Plan = serde_json::from_value(json!({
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
                Event::Message {
                    message: "working".to_owned(),
                },
                json!({"type": "message", "message": "working"}),
            ),
            (
                Event::Completed {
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
                Event::Failed {
                    error: ApiError::internal("boom"),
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
            let decoded: Event =
                serde_json::from_value(expected.clone()).expect("deserializes install event");
            // ASSERT
            assert_eq!(serialized, expected);
            assert_eq!(decoded, event);
        }
    }
}
