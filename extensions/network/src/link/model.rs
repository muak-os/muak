//! Typed Link spec, status, condition, and metadata models.

use serde::{Deserialize, Serialize};

/// Finalizer managed by the Link controller.
pub const FINALIZER: &str = "muak.dev/link";

/// Supported Link types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkType {
    /// Linux dummy interface.
    Dummy,
}

/// Desired Link specification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkSpec {
    /// Link type.
    #[serde(rename = "type")]
    pub link_type: LinkType,
    /// Administrative state desired for the link.
    #[serde(default)]
    pub up: bool,
    /// Optional requested maximum transmission unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtu: Option<u32>,
}

/// Standard resource condition carried in Link status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkCondition {
    /// Condition type.
    #[serde(rename = "type")]
    pub kind: String,
    /// Condition status (`True`, `False`, or `Unknown`).
    pub status: String,
    /// Short machine-readable reason.
    pub reason: String,
    /// Human-readable message.
    pub message: String,
    /// Generation observed when the condition was computed.
    pub observed_generation: u64,
    /// Milliseconds since the Unix epoch of the last status transition.
    pub last_transition_time: u64,
}

/// Link status combining controller policy and executor observations.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkStatus {
    /// Controller readiness policy result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<bool>,
    /// Whether the backend link exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exists: Option<bool>,
    /// Whether the backend link is administratively up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<bool>,
    /// Observed maximum transmission unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtu: Option<u32>,
    /// Standard conditions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<LinkCondition>,
}

/// Metadata fields carried into pure Link policy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkMeta {
    /// Spec generation.
    pub generation: u64,
    /// Generation last observed by a status writer.
    pub observed_generation: u64,
    /// Resource version mirrored from wire metadata; runtime pins write preconditions from the wire Resource.
    pub resource_version: u64,
    /// Deletion timestamp when deletion has started.
    pub deletion_timestamp: Option<u64>,
    /// Finalizers currently attached to the resource.
    pub finalizers: Vec<String>,
}

/// Latest Link resource view fed to controller and executor policy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkResource {
    /// Resource metadata.
    pub meta: LinkMeta,
    /// Desired spec.
    pub spec: LinkSpec,
    /// Latest status.
    pub status: LinkStatus,
}

#[cfg(test)]
mod tests {
    use super::{LinkCondition, LinkMeta, LinkResource, LinkSpec, LinkStatus, LinkType};

    #[test]
    fn status_serializes_only_present_fields() {
        // ARRANGE
        let status = LinkStatus {
            ready: Some(false),
            exists: None,
            admin: None,
            mtu: None,
            conditions: vec![LinkCondition {
                kind: String::from("Ready"),
                status: String::from("False"),
                reason: String::from("Progressing"),
                message: String::from("waiting for executor"),
                observed_generation: 2,
                last_transition_time: 100,
            }],
        };

        // ACT
        let value = serde_json::to_value(&status).unwrap();

        // ASSERT
        assert_eq!(value["ready"], serde_json::json!(false));
        assert_eq!(value["conditions"][0]["type"], serde_json::json!("Ready"));
        assert_eq!(
            value["conditions"][0]["observed_generation"],
            serde_json::json!(2_u64)
        );
        assert!(value.get("exists").is_none());
        assert!(value.get("admin").is_none());
        assert!(value.get("mtu").is_none());
    }

    #[test]
    fn spec_defaults_up_false_and_omits_absent_mtu() {
        // ARRANGE
        let value = serde_json::json!({ "type": "dummy" });

        // ACT
        let spec: LinkSpec = serde_json::from_value(value).unwrap();

        // ASSERT
        assert_eq!(spec.link_type, LinkType::Dummy);
        assert!(!spec.up);
        assert_eq!(spec.mtu, None);
    }

    #[test]
    fn resource_borrows_policy_inputs() {
        // ARRANGE
        let resource = LinkResource {
            meta: LinkMeta {
                generation: 1,
                observed_generation: 0,
                resource_version: 1,
                deletion_timestamp: None,
                finalizers: Vec::new(),
            },
            spec: LinkSpec {
                link_type: LinkType::Dummy,
                up: true,
                mtu: Some(1500),
            },
            status: LinkStatus::default(),
        };

        // ACT
        let ready = resource.status.ready;

        // ASSERT
        assert_eq!(ready, None);
        assert_eq!(resource.spec.mtu, Some(1500));
    }
}
