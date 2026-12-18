//! Link controller handler adapting pure policy decisions to the reconcile runtime.

use reconcile_runtime::controller::{Context, Handler, Outcome};
use reconcile_runtime::failure::RuntimeError;
use reconcile_runtime::wire::object::Resource;

use crate::app::{convert, settings};
use crate::link;
use crate::link::controller::Action;

/// Reconcile handler that enforces Link policy through the runtime controller loop.
pub struct Reconciler {
    clock: fn() -> u64,
}

impl Reconciler {
    /// Creates a reconciler using the system clock for condition transition times.
    #[must_use = "the reconciler must be passed to the runtime"]
    pub const fn new() -> Self {
        Self {
            clock: settings::now_ms,
        }
    }
}

impl Default for Reconciler {
    fn default() -> Self {
        Self::new()
    }
}

impl Handler for Reconciler {
    async fn reconcile<'a>(
        &'a mut self,
        resource: Resource,
        mut context: Context<'a>,
    ) -> Result<Outcome, RuntimeError> {
        match planned_action(&resource, (self.clock)())? {
            Action::AddFinalizer { finalizers, .. }
            | Action::RemoveFinalizer { finalizers, .. } => {
                context.update_finalizers(&resource, &finalizers).await?;

                Ok(Outcome::Done)
            }
            Action::WriteStatus {
                status,
                observed_generation,
                ..
            } => {
                let status = convert::status(&status)?;
                context
                    .update_status(&resource, observed_generation, status)
                    .await?;

                Ok(Outcome::Done)
            }
            Action::Noop | Action::Wait => Ok(Outcome::Done),
            Action::Requeue => Ok(Outcome::RequeueImmediate),
        }
    }
}

fn planned_action(resource: &Resource, now: u64) -> Result<Action, RuntimeError> {
    let latest = convert::resource(resource)?;

    Ok(link::controller::decide(&latest, now))
}

#[cfg(test)]
mod tests {
    use reconcile_runtime::wire::object::Resource;
    use serde_json::{Value, json};

    use super::planned_action;
    use crate::app::convert;
    use crate::link::controller::Action;

    fn resource_json(finalizers: &Value, deletion_timestamp: Option<u64>, status: &Value) -> Value {
        json!({
            "api_version": "network.muak.dev/v1alpha1",
            "kind": "Link",
            "name": "dummy0",
            "uid": 1_u64,
            "generation": 2_u64,
            "resource_version": 7_u64,
            "observed_generation": 1_u64,
            "deletion_timestamp": deletion_timestamp,
            "finalizers": finalizers,
            "created_at": 1_u64,
            "updated_at": 7_u64,
            "spec": {"type": "dummy", "up": true, "mtu": 1400},
            "status": status
        })
    }

    #[test]
    fn plans_finalizer_add_for_wire_resource_without_finalizer() {
        // ARRANGE
        let resource = Resource::parse(resource_json(&json!([]), None, &json!({}))).unwrap();

        // ACT
        let action = planned_action(&resource, 100).unwrap();

        // ASSERT
        assert_eq!(
            action,
            Action::AddFinalizer {
                finalizers: vec![String::from("muak.dev/link")],
                resource_version: 7
            }
        );
    }

    #[test]
    fn plans_status_write_preserving_executor_fields_and_observed_generation() {
        // ARRANGE
        let status = json!({
            "ready": false,
            "exists": true,
            "admin": true,
            "mtu": 1500_u64
        });
        let resource =
            Resource::parse(resource_json(&json!(["muak.dev/link"]), None, &status)).unwrap();

        // ACT
        let action = planned_action(&resource, 250).unwrap();

        // ASSERT
        let Action::WriteStatus {
            status,
            observed_generation,
            resource_version,
        } = action
        else {
            panic!("expected status write");
        };
        assert_eq!(observed_generation, 1);
        assert_eq!(resource_version, 7);
        assert_eq!(status.ready, Some(false));
        assert_eq!(status.exists, Some(true));
        assert_eq!(status.admin, Some(true));
        assert_eq!(status.mtu, Some(1500));
        assert_eq!(status.conditions.len(), 1);
        assert_eq!(status.conditions[0].status, "False");
        assert_eq!(status.conditions[0].message, "link does not match spec");
        assert_eq!(status.conditions[0].observed_generation, 2);
        assert_eq!(status.conditions[0].last_transition_time, 250);
        let serialized = convert::status(&status).unwrap();
        assert_eq!(serialized["exists"], json!(true));
        assert_eq!(serialized["mtu"], json!(1500_u64));
    }

    #[test]
    fn plans_deletion_finalizer_removal_only_after_confirmation() {
        // ARRANGE
        let waiting = Resource::parse(resource_json(
            &json!(["muak.dev/link"]),
            Some(50),
            &json!({"exists": true, "admin": true}),
        ))
        .unwrap();
        let mut confirmed_value = resource_json(
            &json!(["muak.dev/link", "other.example/keep"]),
            Some(50),
            &json!({"exists": false, "admin": false}),
        );
        confirmed_value["observed_generation"] = json!(2_u64);
        let confirmed = Resource::parse(confirmed_value).unwrap();

        // ACT
        let waiting_action = planned_action(&waiting, 60).unwrap();
        let confirmed_action = planned_action(&confirmed, 60).unwrap();

        // ASSERT
        assert_eq!(waiting_action, Action::Wait);
        assert_eq!(
            confirmed_action,
            Action::RemoveFinalizer {
                finalizers: vec![String::from("other.example/keep")],
                resource_version: 7
            }
        );
    }
}
