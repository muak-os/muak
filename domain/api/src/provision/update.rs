//! Update prepare request, progress events, and update status types.

use serde::{Deserialize, Serialize};

/// Request to prepare an update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareRequest {
    /// Target version to prepare.
    pub version: String,
    /// Optional configuration override text.
    #[serde(default)]
    pub config: Option<String>,
    /// Whether to force preparation despite warnings.
    #[serde(default)]
    pub force: bool,
    /// Whether to prepare from offline artifacts.
    #[serde(default)]
    pub offline: bool,
}

/// State of a node during update preparation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeState {
    /// State not specified.
    Unspecified,
    /// Node work started.
    Started,
    /// Node work completed.
    Completed,
    /// Node work failed.
    Failed,
}

/// Event emitted on the update prepare progress stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PrepareEvent {
    /// Human-readable progress message.
    Message {
        /// Progress message text.
        message: String,
    },
    /// A preparation stage started.
    StageStarted {
        /// Stage label.
        label: String,
    },
    /// A preparation stage completed.
    StageCompleted {
        /// Stage label.
        label: String,
    },
    /// Artifact sizing information became available.
    Sized {
        /// Number of artifacts.
        artifacts: u32,
        /// Total bytes, when known.
        bytes: Option<u64>,
    },
    /// A preparation node changed state.
    Node {
        /// Node name.
        node: String,
        /// Node state.
        state: NodeState,
    },
    /// Detail note for a node or the overall preparation.
    Note {
        /// Optional node name.
        node: Option<String>,
        /// Note text.
        message: String,
        /// Whether this is a detail note.
        detail: bool,
    },
    /// Byte progress for one artifact.
    ArtifactBytes {
        /// Zero-based artifact index.
        artifact_index: u32,
        /// Bytes processed so far.
        current: u64,
    },
    /// System is already at the requested version.
    AlreadyCurrent {
        /// Human-readable status message.
        message: String,
    },
    /// Update was prepared successfully.
    Prepared {
        /// Identifier of the prepared update.
        update_id: String,
    },
    /// Update preparation failed.
    Failed {
        /// Structured failure error.
        error: crate::error::ApiError,
    },
}

/// Status of an update identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// No preparation state is known for the identifier.
    Unknown,
    /// Update is prepared or in progress.
    Pending,
    /// Update was committed.
    Committed,
    /// Update was rolled back.
    RolledBack,
}

/// Current state of an update identifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Update status.
    pub status: Status,
    /// Optional reason, for example for a rollback.
    pub reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    use super::{NodeState, PrepareEvent, PrepareRequest, State, Status};
    use crate::error::ApiError;

    fn roundtrip<T>(value: &T)
    where
        T: Serialize + DeserializeOwned + PartialEq + core::fmt::Debug,
    {
        let json = serde_json::to_string(value).expect("serializes value");
        let decoded: T = serde_json::from_str(&json).expect("deserializes value");
        assert_eq!(&decoded, value, "roundtrip must preserve value");
    }

    #[test]
    fn prepare_request_defaults_and_rejects_unknown_fields() {
        // ARRANGE
        let request = PrepareRequest {
            version: "2.0.0".to_owned(),
            config: Some("cfg".to_owned()),
            force: true,
            offline: true,
        };

        // ACT
        let defaults: PrepareRequest =
            serde_json::from_value(json!({"version": "2.0.0"})).expect("deserializes defaults");
        let null_config: PrepareRequest =
            serde_json::from_value(json!({"version": "2.0.0", "config": null}))
                .expect("accepts null config");
        let unknown = serde_json::from_value::<PrepareRequest>(json!({
            "version": "2.0.0",
            "extra": 1_i32
        }));
        let missing = serde_json::from_value::<PrepareRequest>(json!({}));
        let request_json = serde_json::to_value(&request).expect("serializes prepare request");

        // ASSERT
        assert_eq!(
            defaults,
            PrepareRequest {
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
                PrepareEvent::Message {
                    message: "pulling".to_owned(),
                },
                json!({"type": "message", "message": "pulling"}),
            ),
            (
                PrepareEvent::StageStarted {
                    label: "download".to_owned(),
                },
                json!({"type": "stage_started", "label": "download"}),
            ),
            (
                PrepareEvent::StageCompleted {
                    label: "download".to_owned(),
                },
                json!({"type": "stage_completed", "label": "download"}),
            ),
            (
                PrepareEvent::Sized {
                    artifacts: 3,
                    bytes: Some(1024),
                },
                json!({"type": "sized", "artifacts": 3_u32, "bytes": 1024_u64}),
            ),
            (
                PrepareEvent::Sized {
                    artifacts: 3,
                    bytes: None,
                },
                json!({"type": "sized", "artifacts": 3_u32, "bytes": null}),
            ),
            (
                PrepareEvent::Node {
                    node: "boot".to_owned(),
                    state: NodeState::Started,
                },
                json!({"type": "node", "node": "boot", "state": "started"}),
            ),
            (
                PrepareEvent::Note {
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
                PrepareEvent::Note {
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
            let decoded: PrepareEvent =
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
                PrepareEvent::ArtifactBytes {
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
                PrepareEvent::AlreadyCurrent {
                    message: "already".to_owned(),
                },
                json!({"type": "already_current", "message": "already"}),
            ),
            (
                PrepareEvent::Prepared {
                    update_id: "u-1".to_owned(),
                },
                json!({"type": "prepared", "update_id": "u-1"}),
            ),
            (
                PrepareEvent::Failed {
                    error: ApiError::unavailable("down"),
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
            let decoded: PrepareEvent =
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
        let sized_a: PrepareEvent =
            serde_json::from_value(sized_absent).expect("sized absent bytes");
        let sized_b: PrepareEvent = serde_json::from_value(sized_null).expect("sized null bytes");
        let note_a: PrepareEvent = serde_json::from_value(note_absent).expect("note absent node");
        let note_b: PrepareEvent = serde_json::from_value(note_null).expect("note null node");

        // ASSERT
        assert_eq!(
            sized_a,
            PrepareEvent::Sized {
                artifacts: 1,
                bytes: None,
            }
        );
        assert_eq!(sized_a, sized_b);
        assert_eq!(
            note_a,
            PrepareEvent::Note {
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
            (Status::Unknown, json!("unknown")),
            (Status::Pending, json!("pending")),
            (Status::Committed, json!("committed")),
            (Status::RolledBack, json!("rolled_back")),
        ];
        let states = [
            (NodeState::Unspecified, json!("unspecified")),
            (NodeState::Started, json!("started")),
            (NodeState::Completed, json!("completed")),
            (NodeState::Failed, json!("failed")),
        ];
        let state = State {
            status: Status::RolledBack,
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
        let absent: State = serde_json::from_value(json!({"status": "pending"}))
            .expect("deserializes absent reason");
        let null: State = serde_json::from_value(json!({"status": "pending", "reason": null}))
            .expect("deserializes null reason");
        let unknown: State = serde_json::from_value(json!({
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
            State {
                status: Status::Pending,
                reason: None,
            }
        );
        assert_eq!(absent, null);
        assert_eq!(unknown, absent);
        roundtrip(&state);
    }
}
