//! Pure controller policy for Link resources.

use crate::link::model::{FINALIZER, LinkCondition, LinkResource, LinkSpec, LinkStatus};

const READY_KIND: &str = "Ready";
const READY_TRUE: &str = "True";
const READY_FALSE: &str = "False";
const READY_REASON: &str = "Ready";
const PROGRESSING_REASON: &str = "Progressing";
const READY_MESSAGE: &str = "link matches spec";
const WAITING_MESSAGE: &str = "waiting for executor";
const MISMATCH_MESSAGE: &str = "link does not match spec";

/// Action the controller must perform for the latest Link resource.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Add the controller finalizer using the full list and pinned version.
    AddFinalizer {
        /// Complete finalizer list after the addition.
        finalizers: Vec<String>,
        /// Resource version precondition.
        resource_version: u64,
    },
    /// Remove the controller finalizer using the remaining list and pinned version.
    RemoveFinalizer {
        /// Complete finalizer list after the removal.
        finalizers: Vec<String>,
        /// Resource version precondition.
        resource_version: u64,
    },
    /// Write the computed status using the observed generation and pinned version.
    WriteStatus {
        /// Complete replacement status preserving executor fields.
        status: LinkStatus,
        /// Observed generation to submit with the status.
        observed_generation: u64,
        /// Resource version precondition.
        resource_version: u64,
    },
    /// No write is needed because the current resource already matches policy.
    Noop,
    /// Wait for a future watch event before acting again.
    Wait,
    /// Requeue immediately, for example after a conflict or stale read.
    Requeue,
}

/// Returns whether the Link fields satisfy the ready policy.
#[must_use = "callers need the readiness decision"]
pub fn is_ready(spec: &LinkSpec, status: &LinkStatus) -> bool {
    status.exists == Some(true)
        && status.admin == Some(spec.up)
        && spec.mtu.is_none_or(|mtu| status.mtu == Some(mtu))
}

/// Returns whether executor deletion has been confirmed by the latest status.
///
/// Deletion is confirmed when the status reports the link as absent at a generation at least as new
/// as the spec generation. A newer observed generation is accepted because the status already
/// reflects a later observation.
#[must_use = "callers need the deletion handshake answer"]
pub fn is_deletion_confirmed(resource: &LinkResource) -> bool {
    resource.meta.observed_generation >= resource.meta.generation
        && resource.status.exists == Some(false)
}

/// Computes the next pure controller action for the latest Link resource.
#[must_use = "the controller action must be executed or inspected"]
pub fn decide(resource: &LinkResource, now: u64) -> Action {
    if resource.meta.deletion_timestamp.is_some() {
        return deletion_action(resource);
    }
    if !has_finalizer(resource) {
        let mut finalizers = resource.meta.finalizers.clone();
        finalizers.push(String::from(FINALIZER));
        return Action::AddFinalizer {
            finalizers,
            resource_version: resource.meta.resource_version,
        };
    }
    status_action(resource, now)
}

fn deletion_action(resource: &LinkResource) -> Action {
    if !is_deletion_confirmed(resource) {
        return Action::Wait;
    }
    if !has_finalizer(resource) {
        return Action::Noop;
    }
    let finalizers = resource
        .meta
        .finalizers
        .iter()
        .filter(|name| name.as_str() != FINALIZER)
        .cloned()
        .collect();

    Action::RemoveFinalizer {
        finalizers,
        resource_version: resource.meta.resource_version,
    }
}

fn has_finalizer(resource: &LinkResource) -> bool {
    resource
        .meta
        .finalizers
        .iter()
        .any(|name| name == FINALIZER)
}

fn status_action(resource: &LinkResource, now: u64) -> Action {
    let status = computed_status(resource, now);
    if status == resource.status {
        return Action::Noop;
    }

    Action::WriteStatus {
        status,
        observed_generation: resource.meta.observed_generation,
        resource_version: resource.meta.resource_version,
    }
}

fn computed_status(resource: &LinkResource, now: u64) -> LinkStatus {
    let ready = is_ready(&resource.spec, &resource.status);
    let (status, reason, message) = if ready {
        (READY_TRUE, READY_REASON, READY_MESSAGE)
    } else if awaits_executor(&resource.status) {
        (READY_FALSE, PROGRESSING_REASON, WAITING_MESSAGE)
    } else {
        (READY_FALSE, PROGRESSING_REASON, MISMATCH_MESSAGE)
    };
    let condition = LinkCondition {
        kind: String::from(READY_KIND),
        status: String::from(status),
        reason: String::from(reason),
        message: String::from(message),
        observed_generation: resource.meta.generation,
        last_transition_time: transition_time(&resource.status.conditions, status, now),
    };
    let mut computed = resource.status.clone();
    computed.ready = Some(ready);
    computed.conditions = vec![condition];

    computed
}

fn awaits_executor(status: &LinkStatus) -> bool {
    status.exists != Some(true) || status.admin.is_none()
}

fn transition_time(conditions: &[LinkCondition], status: &str, now: u64) -> u64 {
    conditions
        .iter()
        .find(|condition| condition.kind == READY_KIND && condition.status == status)
        .map_or(now, |condition| condition.last_transition_time)
}

#[cfg(test)]
mod tests {
    use super::{Action, decide, is_deletion_confirmed, is_ready};
    use crate::link::model::{
        FINALIZER, LinkCondition, LinkMeta, LinkResource, LinkSpec, LinkStatus, LinkType,
    };

    fn spec(up: bool, mtu: Option<u32>) -> LinkSpec {
        LinkSpec {
            link_type: LinkType::Dummy,
            up,
            mtu,
        }
    }

    fn resource(spec: LinkSpec, status: LinkStatus) -> LinkResource {
        LinkResource {
            meta: LinkMeta {
                generation: 2,
                observed_generation: 1,
                resource_version: 7,
                deletion_timestamp: None,
                finalizers: vec![String::from(FINALIZER)],
            },
            spec,
            status,
        }
    }

    fn ready_condition(status: &str, transition: u64) -> LinkCondition {
        LinkCondition {
            kind: String::from("Ready"),
            status: String::from(status),
            reason: String::from(if status == "True" {
                "Ready"
            } else {
                "Progressing"
            }),
            message: String::from("previous"),
            observed_generation: 1,
            last_transition_time: transition,
        }
    }

    #[test]
    fn readiness_truth_table() {
        // ARRANGE
        let up = LinkStatus {
            exists: Some(true),
            admin: Some(true),
            mtu: Some(1500),
            ..LinkStatus::default()
        };
        let down = LinkStatus {
            exists: Some(true),
            admin: Some(false),
            mtu: Some(1500),
            ..LinkStatus::default()
        };
        let absent_up = LinkStatus {
            exists: Some(false),
            ..up.clone()
        };
        let absent_down = LinkStatus {
            exists: Some(false),
            ..down.clone()
        };

        // ACT
        let results = [
            is_ready(&spec(true, Some(1500)), &up),
            is_ready(&spec(true, None), &up),
            is_ready(&spec(true, Some(1400)), &up),
            is_ready(&spec(true, None), &down),
            is_ready(&spec(false, None), &down),
            is_ready(&spec(false, Some(1500)), &down),
            is_ready(&spec(false, Some(1400)), &down),
            is_ready(&spec(false, None), &up),
            is_ready(&spec(true, None), &absent_up),
            is_ready(&spec(false, None), &absent_down),
            is_ready(&spec(true, None), &LinkStatus::default()),
        ];

        // ASSERT
        assert_eq!(
            results,
            [
                true, true, false, false, true, true, false, false, false, false, false
            ]
        );
    }

    #[test]
    fn adds_missing_finalizer_preserving_others() {
        // ARRANGE
        let mut latest = resource(spec(true, None), LinkStatus::default());
        latest.meta.finalizers = vec![String::from("other.example/keep")];

        // ACT
        let action = decide(&latest, 100);

        // ASSERT
        assert_eq!(
            action,
            Action::AddFinalizer {
                finalizers: vec![String::from("other.example/keep"), String::from(FINALIZER)],
                resource_version: 7
            }
        );
    }

    #[test]
    fn writes_initial_progressing_status_preserving_raw_fields() {
        // ARRANGE
        let mut latest = resource(
            spec(true, Some(1500)),
            LinkStatus {
                ready: Some(true),
                exists: None,
                admin: None,
                mtu: None,
                conditions: Vec::new(),
            },
        );
        latest.meta.generation = 3;
        latest.meta.observed_generation = 1;

        // ACT
        let action = decide(&latest, 200);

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
        assert_eq!(status.exists, None);
        assert_eq!(status.admin, None);
        assert_eq!(status.mtu, None);
        assert_eq!(status.conditions.len(), 1);
        assert_eq!(status.conditions[0].kind, "Ready");
        assert_eq!(status.conditions[0].status, "False");
        assert_eq!(status.conditions[0].reason, "Progressing");
        assert_eq!(status.conditions[0].message, "waiting for executor");
        assert_eq!(status.conditions[0].observed_generation, 3);
        assert_eq!(status.conditions[0].last_transition_time, 200);
    }

    #[test]
    fn writes_ready_true_when_policy_matches() {
        // ARRANGE
        let latest = resource(
            spec(true, Some(1400)),
            LinkStatus {
                exists: Some(true),
                admin: Some(true),
                mtu: Some(1400),
                ..LinkStatus::default()
            },
        );

        // ACT
        let action = decide(&latest, 300);

        // ASSERT
        let Action::WriteStatus { status, .. } = action else {
            panic!("expected status write");
        };
        assert_eq!(status.ready, Some(true));
        assert_eq!(status.conditions[0].status, "True");
        assert_eq!(status.conditions[0].reason, "Ready");
        assert_eq!(status.conditions[0].message, "link matches spec");
        assert_eq!(status.exists, Some(true));
        assert_eq!(status.admin, Some(true));
        assert_eq!(status.mtu, Some(1400));
    }

    #[test]
    fn writes_mismatch_message_when_mtu_differs() {
        // ARRANGE
        let latest = resource(
            spec(true, Some(1400)),
            LinkStatus {
                ready: Some(false),
                exists: Some(true),
                admin: Some(true),
                mtu: Some(1500),
                conditions: Vec::new(),
            },
        );

        // ACT
        let action = decide(&latest, 450);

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
        assert_eq!(status.conditions[0].kind, "Ready");
        assert_eq!(status.conditions[0].status, "False");
        assert_eq!(status.conditions[0].reason, "Progressing");
        assert_eq!(status.conditions[0].message, "link does not match spec");
        assert_eq!(status.conditions[0].observed_generation, 2);
        assert_eq!(status.conditions[0].last_transition_time, 450);
    }

    #[test]
    fn deletion_waits_when_generation_is_current_but_link_is_not_absent() {
        // ARRANGE
        let mut present = resource(
            spec(true, None),
            LinkStatus {
                exists: Some(true),
                ..LinkStatus::default()
            },
        );
        present.meta.deletion_timestamp = Some(10);
        present.meta.observed_generation = 2;
        let mut unobserved = resource(
            spec(true, None),
            LinkStatus {
                exists: None,
                ..LinkStatus::default()
            },
        );
        unobserved.meta.deletion_timestamp = Some(10);
        unobserved.meta.observed_generation = 2;

        // ACT
        let present_action = decide(&present, 50);
        let unobserved_action = decide(&unobserved, 50);

        // ASSERT
        assert!(!is_deletion_confirmed(&present));
        assert!(!is_deletion_confirmed(&unobserved));
        assert_eq!(present_action, Action::Wait);
        assert_eq!(unobserved_action, Action::Wait);
    }

    #[test]
    fn deletion_accepts_newer_observed_generation_only_when_link_is_absent() {
        // ARRANGE
        let mut absent_newer = resource(
            spec(true, None),
            LinkStatus {
                exists: Some(false),
                ..LinkStatus::default()
            },
        );
        absent_newer.meta.deletion_timestamp = Some(10);
        absent_newer.meta.observed_generation = 3;
        let mut absent_stale = resource(
            spec(true, None),
            LinkStatus {
                exists: Some(false),
                ..LinkStatus::default()
            },
        );
        absent_stale.meta.deletion_timestamp = Some(10);
        absent_stale.meta.observed_generation = 1;

        // ACT
        let newer_action = decide(&absent_newer, 50);
        let stale_action = decide(&absent_stale, 50);

        // ASSERT
        assert!(is_deletion_confirmed(&absent_newer));
        assert!(matches!(newer_action, Action::RemoveFinalizer { .. }));
        assert!(!is_deletion_confirmed(&absent_stale));
        assert_eq!(stale_action, Action::Wait);
    }

    #[test]
    fn writes_mismatch_message_when_observed_state_differs() {
        // ARRANGE
        let latest = resource(
            spec(true, None),
            LinkStatus {
                ready: Some(true),
                exists: Some(true),
                admin: Some(false),
                mtu: None,
                conditions: Vec::new(),
            },
        );

        // ACT
        let action = decide(&latest, 400);

        // ASSERT
        let Action::WriteStatus { status, .. } = action else {
            panic!("expected status write");
        };
        assert_eq!(status.ready, Some(false));
        assert_eq!(status.conditions[0].status, "False");
        assert_eq!(status.conditions[0].reason, "Progressing");
        assert_eq!(status.conditions[0].message, "link does not match spec");
    }

    #[test]
    fn preserves_transition_time_for_same_status_and_updates_on_change() {
        // ARRANGE
        let latest = resource(
            spec(true, None),
            LinkStatus {
                ready: Some(false),
                exists: Some(false),
                admin: None,
                mtu: None,
                conditions: vec![ready_condition("False", 123)],
            },
        );

        // ACT
        let same = decide(&latest, 500);
        let changed_resource = resource(
            spec(true, None),
            LinkStatus {
                ready: Some(false),
                exists: Some(true),
                admin: Some(true),
                mtu: None,
                conditions: vec![ready_condition("False", 123)],
            },
        );
        let changed = decide(&changed_resource, 600);

        // ASSERT
        let Action::WriteStatus { status, .. } = same else {
            panic!("expected status write");
        };
        assert_eq!(status.conditions[0].last_transition_time, 123);
        let Action::WriteStatus { status, .. } = changed else {
            panic!("expected status write");
        };
        assert_eq!(status.conditions[0].status, "True");
        assert_eq!(status.conditions[0].last_transition_time, 600);
    }

    #[test]
    fn noop_when_status_already_matches_policy() {
        // ARRANGE
        let latest = resource(
            spec(true, None),
            LinkStatus {
                ready: Some(true),
                exists: Some(true),
                admin: Some(true),
                mtu: Some(1500),
                conditions: vec![LinkCondition {
                    kind: String::from("Ready"),
                    status: String::from("True"),
                    reason: String::from("Ready"),
                    message: String::from("link matches spec"),
                    observed_generation: 2,
                    last_transition_time: 123,
                }],
            },
        );

        // ACT
        let action = decide(&latest, 900);

        // ASSERT
        assert_eq!(action, Action::Noop);
    }

    #[test]
    fn waits_until_deletion_is_confirmed() {
        // ARRANGE
        let mut unobserved = resource(
            spec(true, None),
            LinkStatus {
                exists: Some(false),
                ..LinkStatus::default()
            },
        );
        unobserved.meta.deletion_timestamp = Some(10);
        let mut present = resource(
            spec(true, None),
            LinkStatus {
                exists: Some(true),
                admin: Some(true),
                ..LinkStatus::default()
            },
        );
        present.meta.deletion_timestamp = Some(10);

        // ACT
        let stale = decide(&unobserved, 50);
        let still_present = decide(&present, 50);

        // ASSERT
        assert!(!is_deletion_confirmed(&unobserved));
        assert!(!is_deletion_confirmed(&present));
        assert_eq!(stale, Action::Wait);
        assert_eq!(still_present, Action::Wait);
    }

    #[test]
    fn removes_finalizer_once_deletion_is_confirmed() {
        // ARRANGE
        let mut latest = resource(
            spec(true, None),
            LinkStatus {
                exists: Some(false),
                admin: Some(false),
                ..LinkStatus::default()
            },
        );
        latest.meta.deletion_timestamp = Some(10);
        latest.meta.observed_generation = 2;
        latest.meta.finalizers = vec![String::from("other.example/keep"), String::from(FINALIZER)];

        // ACT
        let action = decide(&latest, 50);

        // ASSERT
        assert!(is_deletion_confirmed(&latest));
        assert_eq!(
            action,
            Action::RemoveFinalizer {
                finalizers: vec![String::from("other.example/keep")],
                resource_version: 7
            }
        );
    }

    #[test]
    fn noop_when_deletion_confirmed_without_controller_finalizer() {
        // ARRANGE
        let mut latest = resource(
            spec(true, None),
            LinkStatus {
                exists: Some(false),
                ..LinkStatus::default()
            },
        );
        latest.meta.deletion_timestamp = Some(10);
        latest.meta.observed_generation = 2;
        latest.meta.finalizers.clear();

        // ACT
        let action = decide(&latest, 50);

        // ASSERT
        assert_eq!(action, Action::Noop);
    }
}
