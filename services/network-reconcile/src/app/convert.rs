//! Conversions between reconcile wire resources and pure Link models.

use reconcile_runtime::failure::RuntimeError;
use reconcile_runtime::wire::object::Resource;
use serde_json::Value;

use crate::handler::model::{LinkMeta, LinkResource, LinkSpec, LinkStatus};

/// Converts a reconcile wire resource into the pure Link policy view.
///
/// # Errors
///
/// Returns [`RuntimeError::Json`] when the spec or status does not match the Link model.
pub(crate) fn resource(resource: &Resource) -> Result<LinkResource, RuntimeError> {
    let spec: LinkSpec = serde_json::from_value(resource.spec().clone())?;
    let status: LinkStatus = match resource.status() {
        Some(value) => serde_json::from_value(value.clone())?,
        None => LinkStatus::default(),
    };
    let meta = LinkMeta {
        generation: resource.generation(),
        observed_generation: resource.observed_generation(),
        resource_version: resource.resource_version(),
        deletion_timestamp: resource.deletion_timestamp(),
        finalizers: resource
            .finalizers()
            .into_iter()
            .map(str::to_owned)
            .collect(),
    };

    Ok(LinkResource { meta, spec, status })
}

/// Serializes a pure Link status into the JSON status payload.
///
/// # Errors
///
/// Returns [`RuntimeError::Json`] when the status cannot be serialized.
pub(crate) fn status(status: &LinkStatus) -> Result<Value, RuntimeError> {
    serde_json::to_value(status).map_err(RuntimeError::from)
}

#[cfg(test)]
mod tests {
    use reconcile_runtime::wire::object::Resource;
    use serde_json::{Value, json};

    use super::{resource, status};
    use crate::handler::model::{LinkCondition, LinkStatus, LinkType};

    fn resource_json(status: Option<Value>) -> Value {
        let mut value = json!({
            "api_version": "network.muak.dev/v1alpha1",
            "kind": "Link",
            "name": "dummy0",
            "uid": 4_u64,
            "generation": 3_u64,
            "resource_version": 9_u64,
            "observed_generation": 2_u64,
            "deletion_timestamp": 50_u64,
            "finalizers": ["muak.dev/link", "other.example/keep"],
            "created_at": 1_u64,
            "updated_at": 9_u64,
            "spec": {"type": "dummy", "up": true, "mtu": 1500_u64}
        });
        if let Some(status) = status {
            value["status"] = status;
        }

        value
    }

    fn controller_status() -> Value {
        json!({
            "ready": true,
            "exists": true,
            "admin": true,
            "mtu": 1500_u64,
            "conditions": [{
                "type": "Ready",
                "status": "True",
                "reason": "Ready",
                "message": "link matches spec",
                "observed_generation": 2_u64,
                "last_transition_time": 44_u64
            }]
        })
    }

    #[test]
    fn converts_wire_resource_into_link_model() {
        // ARRANGE
        let wire = Resource::parse(resource_json(Some(controller_status()))).unwrap();

        // ACT
        let model = resource(&wire).unwrap();

        // ASSERT
        assert_eq!(model.meta.generation, 3);
        assert_eq!(model.meta.observed_generation, 2);
        assert_eq!(model.meta.resource_version, 9);
        assert_eq!(model.meta.deletion_timestamp, Some(50));
        assert_eq!(
            model.meta.finalizers,
            vec![
                String::from("muak.dev/link"),
                String::from("other.example/keep")
            ]
        );
        assert_eq!(model.spec.link_type, LinkType::Dummy);
        assert!(model.spec.up);
        assert_eq!(model.spec.mtu, Some(1500));
        assert_eq!(model.status.ready, Some(true));
        assert_eq!(model.status.exists, Some(true));
        assert_eq!(model.status.admin, Some(true));
        assert_eq!(model.status.mtu, Some(1500));
        assert_eq!(model.status.conditions.len(), 1);
    }

    #[test]
    fn missing_status_converts_to_empty_link_status() {
        // ARRANGE
        let wire = Resource::parse(resource_json(None)).unwrap();

        // ACT
        let model = resource(&wire).unwrap();

        // ASSERT
        assert_eq!(model.status, LinkStatus::default());
    }

    #[test]
    fn malformed_spec_or_status_reports_json_error() {
        // ARRANGE
        let mut bad_spec = resource_json(None);
        bad_spec["spec"]["type"] = json!("ethernet");
        let mut bad_status = resource_json(None);
        bad_status["status"] = json!({"exists": "yes"});

        // ACT
        let spec_result = Resource::parse(bad_spec)
            .map_err(|error| error.to_string())
            .and_then(|wire| resource(&wire).map_err(|error| error.to_string()));
        let status_result = Resource::parse(bad_status)
            .map_err(|error| error.to_string())
            .and_then(|wire| resource(&wire).map_err(|error| error.to_string()));

        // ASSERT
        let spec_error = spec_result.unwrap_err();
        let status_error = status_result.unwrap_err();
        assert!(spec_error.contains("unknown variant"));
        assert!(status_error.contains("invalid type"));
    }

    #[test]
    fn serializes_status_preserving_fields_and_omitting_absent_values() {
        // ARRANGE
        let value = LinkStatus {
            ready: Some(false),
            exists: Some(true),
            admin: Some(false),
            mtu: None,
            conditions: vec![LinkCondition {
                kind: String::from("Ready"),
                status: String::from("False"),
                reason: String::from("Progressing"),
                message: String::from("link does not match spec"),
                observed_generation: 3,
                last_transition_time: 10,
            }],
        };

        // ACT
        let serialized = status(&value).unwrap();

        // ASSERT
        assert_eq!(
            serialized,
            json!({
                "ready": false,
                "exists": true,
                "admin": false,
                "conditions": [{
                    "type": "Ready",
                    "status": "False",
                    "reason": "Progressing",
                    "message": "link does not match spec",
                    "observed_generation": 3_u64,
                    "last_transition_time": 10_u64
                }]
            })
        );
        assert!(serialized.get("mtu").is_none());
    }
}
