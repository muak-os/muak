//! Configuration document and history wire types.

use serde::{Deserialize, Serialize};

/// Configuration document payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    /// Configuration text.
    pub config: String,
}

/// One configuration change history entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// Unix timestamp of the change.
    pub timestamp: i64,
    /// Update identifier associated with the change.
    pub update_id: String,
    /// Author fingerprint of the change.
    pub author: String,
    /// Kind of configuration change.
    pub change_kind: String,
    /// Reason recorded for the change.
    pub reason: String,
}

/// Configuration change history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    /// History entries ordered by the server.
    pub entries: Vec<HistoryEntry>,
}

/// One rollback history entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollbackEntry {
    /// Update identifier that was rolled back.
    pub update_id: String,
    /// Version that failed and triggered the rollback.
    pub failed_version: String,
    /// Reason recorded for the rollback.
    pub reason: String,
    /// Unix timestamp when the rollback completed.
    pub rolled_back_at: i64,
}

/// Rollback history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rollback {
    /// Rollback entries ordered by the server.
    pub entries: Vec<RollbackEntry>,
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    use super::{Document, History, HistoryEntry, Rollback, RollbackEntry};

    fn roundtrip<T>(value: &T)
    where
        T: Serialize + DeserializeOwned + PartialEq + core::fmt::Debug,
    {
        let json = serde_json::to_string(value).expect("serializes value");
        let decoded: T = serde_json::from_str(&json).expect("deserializes value");
        assert_eq!(&decoded, value, "roundtrip must preserve value");
    }

    #[test]
    fn config_types_roundtrip_and_ignore_unknown_fields() {
        // ARRANGE
        let document = Document {
            config: "key = 'value'".to_owned(),
        };
        let history_entry = HistoryEntry {
            timestamp: 10,
            update_id: "u-1".to_owned(),
            author: "aa:bb".to_owned(),
            change_kind: "update".to_owned(),
            reason: "rotate".to_owned(),
        };
        let history = History {
            entries: vec![history_entry],
        };
        let rollback_entry = RollbackEntry {
            update_id: "u-2".to_owned(),
            failed_version: "1.0.0".to_owned(),
            reason: "failed".to_owned(),
            rolled_back_at: 20,
        };
        let rollback = Rollback {
            entries: vec![rollback_entry],
        };

        // ACT
        let document_json = serde_json::to_value(&document).expect("serializes document");
        let history_json = serde_json::to_value(&history).expect("serializes history");
        let rollback_json = serde_json::to_value(&rollback).expect("serializes rollback");
        let with_unknown: Document = serde_json::from_value(json!({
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
