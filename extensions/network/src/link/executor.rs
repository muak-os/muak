//! Pure executor convergence for Link resources.

use crate::link::model::{LinkResource, LinkStatus};
use crate::link::ports::{BackendError, LinkBackend, LinkObservation};

/// Action the executor must perform after convergence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Publish the observed status using the generation and pinned version.
    WriteStatus {
        /// Complete replacement status preserving controller fields.
        status: LinkStatus,
        /// Observed generation to submit with the status.
        observed_generation: u64,
        /// Resource version precondition.
        resource_version: u64,
    },
    /// Observed status and generation already match the latest resource.
    Noop,
}

/// Converges the backend link to the spec and returns the status update to publish.
///
/// # Errors
///
/// Returns [`BackendError`] when observing or mutating the backend fails.
pub fn converge<B: LinkBackend>(
    name: &str,
    resource: &LinkResource,
    backend: &mut B,
) -> Result<Action, BackendError> {
    let observation = if resource.meta.deletion_timestamp.is_some() {
        backend.delete(name)?;
        backend.observe(name)?
    } else {
        converge_active(name, resource, backend)?
    };
    let mut status = resource.status.clone();
    status.exists = Some(observation.exists);
    status.admin = Some(observation.admin);
    status.mtu = observation.mtu;

    let observed_generation = resource.meta.generation;
    if status == resource.status && resource.meta.observed_generation == observed_generation {
        return Ok(Action::Noop);
    }

    Ok(Action::WriteStatus {
        status,
        observed_generation,
        resource_version: resource.meta.resource_version,
    })
}

fn converge_active<B: LinkBackend>(
    name: &str,
    resource: &LinkResource,
    backend: &mut B,
) -> Result<LinkObservation, BackendError> {
    let mut current = backend.observe(name)?;
    if !current.exists {
        backend.ensure_dummy(name)?;
        current = backend.observe(name)?;
    }
    if let Some(mtu) = resource.spec.mtu
        && current.mtu != Some(mtu)
    {
        backend.set_mtu(name, mtu)?;
    }
    if current.admin != resource.spec.up {
        backend.set_up(name, resource.spec.up)?;
    }

    backend.observe(name)
}

#[cfg(test)]
mod tests {
    use super::{Action, converge};
    use crate::link::model::{
        LinkCondition, LinkMeta, LinkResource, LinkSpec, LinkStatus, LinkType,
    };
    use crate::link::ports::{BackendError, LinkObservation};
    use crate::link::testing::{Call, FakeBackend, Fault};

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
                generation: 3,
                observed_generation: 1,
                resource_version: 9,
                deletion_timestamp: None,
                finalizers: vec![String::from("muak.dev/link")],
            },
            spec,
            status,
        }
    }

    fn controller_status() -> LinkStatus {
        LinkStatus {
            ready: Some(true),
            conditions: vec![LinkCondition {
                kind: String::from("Ready"),
                status: String::from("True"),
                reason: String::from("Ready"),
                message: String::from("link matches spec"),
                observed_generation: 2,
                last_transition_time: 44,
            }],
            ..LinkStatus::default()
        }
    }

    fn observe_count(backend: &FakeBackend) -> usize {
        backend
            .calls()
            .iter()
            .filter(|call| matches!(call, Call::Observe { .. }))
            .count()
    }

    #[test]
    fn creates_missing_link_sets_mtu_and_admin_state() {
        // ARRANGE
        let mut backend = FakeBackend::new();
        let latest = resource(spec(true, Some(1400)), controller_status());

        // ACT
        let action = converge("dummy0", &latest, &mut backend).unwrap();

        // ASSERT
        let Action::WriteStatus {
            status,
            observed_generation,
            resource_version,
        } = action
        else {
            panic!("expected status write");
        };
        assert_eq!(observed_generation, 3);
        assert_eq!(resource_version, 9);
        assert_eq!(status.exists, Some(true));
        assert_eq!(status.admin, Some(true));
        assert_eq!(status.mtu, Some(1400));
        assert_eq!(status.ready, Some(true));
        assert_eq!(status.conditions, controller_status().conditions);
        assert_eq!(
            backend.link("dummy0"),
            Some(&LinkObservation {
                exists: true,
                admin: true,
                mtu: Some(1400)
            })
        );
        assert!(backend.calls().iter().any(|call| matches!(
            call,
            Call::EnsureDummy { name } if name == "dummy0"
        )));
        assert!(backend.calls().iter().any(|call| matches!(
            call,
            Call::SetMtu { name, mtu } if name == "dummy0" && *mtu == 1400
        )));
        assert!(backend.calls().iter().any(|call| matches!(
            call,
            Call::SetUp { name, up } if name == "dummy0" && *up
        )));
    }

    #[test]
    fn leaves_mtu_untouched_when_spec_omits_it() {
        // ARRANGE
        let mut backend = FakeBackend::new();
        backend.insert_link(
            "dummy0",
            LinkObservation {
                exists: true,
                admin: false,
                mtu: Some(9000),
            },
        );
        let latest = resource(spec(false, None), LinkStatus::default());

        // ACT
        let action = converge("dummy0", &latest, &mut backend).unwrap();

        // ASSERT
        let Action::WriteStatus { status, .. } = action else {
            panic!("expected status write");
        };
        assert_eq!(status.mtu, Some(9000));
        assert_eq!(status.admin, Some(false));
        assert!(!backend.calls().iter().any(|call| matches!(
            call,
            Call::EnsureDummy { .. } | Call::SetMtu { .. } | Call::SetUp { .. }
        )));
    }

    #[test]
    fn repeated_converge_is_idempotent_and_noop() {
        // ARRANGE
        let mut backend = FakeBackend::new();
        let mut latest = resource(spec(true, Some(1500)), LinkStatus::default());
        let Action::WriteStatus {
            status,
            observed_generation,
            ..
        } = converge("dummy0", &latest, &mut backend).unwrap()
        else {
            panic!("expected initial write");
        };
        latest.status = status;
        latest.meta.observed_generation = observed_generation;
        let calls_before = backend.calls().len();

        // ACT
        let action = converge("dummy0", &latest, &mut backend).unwrap();

        // ASSERT
        assert_eq!(action, Action::Noop);
        let new_calls = &backend.calls()[calls_before..];
        assert_eq!(observe_count(&backend), 5);
        assert!(!new_calls.iter().any(|call| matches!(
            call,
            Call::EnsureDummy { .. } | Call::SetMtu { .. } | Call::SetUp { .. }
        )));
    }

    #[test]
    fn changes_admin_state_without_recreating_existing_link() {
        // ARRANGE
        let mut backend = FakeBackend::new();
        backend.insert_link(
            "dummy0",
            LinkObservation {
                exists: true,
                admin: true,
                mtu: Some(1500),
            },
        );
        let latest = resource(spec(false, Some(1500)), LinkStatus::default());

        // ACT
        converge("dummy0", &latest, &mut backend).unwrap();

        // ASSERT
        assert_eq!(
            backend.link("dummy0"),
            Some(&LinkObservation {
                exists: true,
                admin: false,
                mtu: Some(1500)
            })
        );
        assert!(
            !backend
                .calls()
                .iter()
                .any(|call| matches!(call, Call::EnsureDummy { .. } | Call::SetMtu { .. }))
        );
        assert!(backend.calls().iter().any(|call| matches!(
            call,
            Call::SetUp { name, up } if name == "dummy0" && !up
        )));
    }

    #[test]
    fn deletion_removes_link_and_clears_observed_mtu() {
        // ARRANGE
        let mut backend = FakeBackend::new();
        backend.insert_link(
            "dummy0",
            LinkObservation {
                exists: true,
                admin: true,
                mtu: Some(1500),
            },
        );
        let mut latest = resource(spec(true, Some(1500)), controller_status());
        latest.meta.deletion_timestamp = Some(20);

        // ACT
        let action = converge("dummy0", &latest, &mut backend).unwrap();

        // ASSERT
        let Action::WriteStatus {
            status,
            observed_generation,
            ..
        } = action
        else {
            panic!("expected deletion status write");
        };
        assert_eq!(status.exists, Some(false));
        assert_eq!(status.admin, Some(false));
        assert_eq!(status.mtu, None);
        assert_eq!(status.ready, Some(true));
        assert_eq!(status.conditions, controller_status().conditions);
        assert_eq!(observed_generation, 3);
        assert_eq!(backend.link("dummy0"), None);
        assert!(backend.calls().iter().any(|call| matches!(
            call,
            Call::Delete { name } if name == "dummy0"
        )));
    }

    #[test]
    fn deletion_of_missing_link_succeeds_idempotently() {
        // ARRANGE
        let mut backend = FakeBackend::new();
        let mut latest = resource(
            spec(true, None),
            LinkStatus {
                exists: Some(false),
                admin: Some(false),
                ..LinkStatus::default()
            },
        );
        latest.meta.deletion_timestamp = Some(20);
        latest.meta.observed_generation = 3;

        // ACT
        let action = converge("dummy0", &latest, &mut backend).unwrap();

        // ASSERT
        assert_eq!(action, Action::Noop);
    }

    #[test]
    fn backend_failure_returns_error_without_status_write() {
        // ARRANGE
        let mut observe_backend = FakeBackend::new();
        observe_backend.inject_fault(Fault::Observe);
        let latest = resource(spec(true, None), LinkStatus::default());
        let mut mtu_backend = FakeBackend::new();
        mtu_backend.inject_fault(Fault::SetMtu);
        let mtu_latest = resource(spec(true, Some(1400)), LinkStatus::default());
        let mut delete_backend = FakeBackend::new();
        delete_backend.insert_link(
            "dummy0",
            LinkObservation {
                exists: true,
                admin: true,
                mtu: Some(1500),
            },
        );
        delete_backend.inject_fault(Fault::Delete);
        let mut deleting = latest.clone();
        deleting.meta.deletion_timestamp = Some(30);

        // ACT
        let observe_result = converge("dummy0", &latest, &mut observe_backend);
        let mtu_result = converge("dummy0", &mtu_latest, &mut mtu_backend);
        let delete_result = converge("dummy0", &deleting, &mut delete_backend);

        // ASSERT
        assert!(matches!(observe_result, Err(BackendError { .. })));
        assert!(matches!(mtu_result, Err(BackendError { .. })));
        assert!(matches!(delete_result, Err(BackendError { .. })));
        assert_eq!(
            mtu_backend.link("dummy0").map(|link| link.mtu),
            Some(Some(1500))
        );
        assert!(delete_backend.link("dummy0").is_some());
    }

    #[test]
    fn ensure_dummy_and_set_up_faults_return_errors_without_mutation() {
        // ARRANGE
        let mut ensure_backend = FakeBackend::new();
        ensure_backend.inject_fault(Fault::EnsureDummy);
        let latest = resource(spec(true, None), controller_status());
        let mut set_up_backend = FakeBackend::new();
        set_up_backend.insert_link(
            "dummy0",
            LinkObservation {
                exists: true,
                admin: false,
                mtu: Some(1500),
            },
        );
        set_up_backend.inject_fault(Fault::SetUp);
        let set_up_latest = resource(spec(true, Some(1500)), controller_status());

        // ACT
        let ensure_result = converge("dummy0", &latest, &mut ensure_backend);
        let set_up_result = converge("dummy0", &set_up_latest, &mut set_up_backend);

        // ASSERT
        assert!(matches!(ensure_result, Err(BackendError { .. })));
        assert_eq!(ensure_backend.link("dummy0"), None);
        assert!(matches!(set_up_result, Err(BackendError { .. })));
        assert_eq!(
            set_up_backend.link("dummy0"),
            Some(&LinkObservation {
                exists: true,
                admin: false,
                mtu: Some(1500)
            })
        );
    }

    #[test]
    fn publishes_observation_generation_without_touching_other_fields() {
        // ARRANGE
        let mut backend = FakeBackend::new();
        backend.insert_link(
            "dummy0",
            LinkObservation {
                exists: true,
                admin: true,
                mtu: Some(1500),
            },
        );
        let mut latest = resource(spec(true, Some(1500)), controller_status());
        latest.meta.observed_generation = 0;

        // ACT
        let action = converge("dummy0", &latest, &mut backend).unwrap();

        // ASSERT
        assert_eq!(
            action,
            Action::WriteStatus {
                status: LinkStatus {
                    ready: Some(true),
                    exists: Some(true),
                    admin: Some(true),
                    mtu: Some(1500),
                    conditions: controller_status().conditions,
                },
                observed_generation: 3,
                resource_version: 9
            }
        );
    }
}
