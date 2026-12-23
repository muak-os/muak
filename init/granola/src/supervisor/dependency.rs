use std::collections::HashMap;

use granola_api::service::Status;

use super::service::{Service, ServiceState};

/// Checks if all dependencies of a service definition are in the `Ready` state.
pub(super) fn are_satisfied(service: &Service, services: &HashMap<String, ServiceState>) -> bool {
    service.depends_on.iter().all(|dep| {
        services
            .get(dep)
            .is_some_and(|state| state.status() == &Status::Ready)
    })
}

/// Returns the names of all `Pending` services whose dependencies are satisfied.
pub(super) fn collect_startable(services: &HashMap<String, ServiceState>) -> Vec<String> {
    services
        .iter()
        .filter(|&(_, state)| {
            state.status() == &Status::Pending && are_satisfied(&state.service, services)
        })
        .map(|(name, _)| name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_service(name: &str, depends_on: &[&str]) -> Service {
        Service {
            name: name.to_owned(),
            command: String::new(),
            depends_on: depends_on.iter().copied().map(str::to_owned).collect(),
            sandbox: None,
        }
    }

    fn make_state(service: Service, status: &Status) -> ServiceState {
        let mut state = ServiceState::new(service);
        match *status {
            Status::Pending => {}
            Status::Starting => {
                state.mark_started(0);
            }
            Status::Ready => {
                state.mark_ready();
            }
            Status::Degraded => {
                state.mark_degraded();
            }
            Status::Stopping => {
                state.mark_stopping();
            }
            Status::Failed => {
                state.fail();
            }
        }
        state
    }

    #[test]
    fn no_deps_is_always_satisfied() {
        // ARRANGE
        let svc = make_service("a", &[]);
        let map = HashMap::new();

        // ACT
        let satisfied = are_satisfied(&svc, &map);

        // ASSERT
        assert!(satisfied);
    }

    #[test]
    fn dep_ready_is_satisfied() {
        // ARRANGE
        let svc = make_service("b", &["a"]);
        let mut map = HashMap::new();
        map.insert(
            "a".to_owned(),
            make_state(make_service("a", &[]), &Status::Ready),
        );

        // ACT
        let satisfied = are_satisfied(&svc, &map);

        // ASSERT
        assert!(satisfied);
    }

    #[test]
    fn dep_pending_is_not_satisfied() {
        // ARRANGE
        let svc = make_service("b", &["a"]);
        let mut map = HashMap::new();
        map.insert(
            "a".to_owned(),
            make_state(make_service("a", &[]), &Status::Pending),
        );

        // ACT
        let satisfied = are_satisfied(&svc, &map);

        // ASSERT
        assert!(!satisfied);
    }

    #[test]
    fn dep_missing_is_not_satisfied() {
        // ARRANGE
        let svc = make_service("b", &["a"]);
        let map = HashMap::new();

        // ACT
        let satisfied = are_satisfied(&svc, &map);

        // ASSERT
        assert!(!satisfied);
    }

    #[test]
    fn all_deps_must_be_ready() {
        // ARRANGE
        let svc = make_service("c", &["a", "b"]);
        let mut map = HashMap::new();
        map.insert(
            "a".to_owned(),
            make_state(make_service("a", &[]), &Status::Ready),
        );
        map.insert(
            "b".to_owned(),
            make_state(make_service("b", &[]), &Status::Pending),
        );

        // ACT
        let satisfied = are_satisfied(&svc, &map);

        // ASSERT
        assert!(!satisfied);
    }

    #[test]
    fn empty_map_returns_empty() {
        // ARRANGE
        let map = HashMap::new();

        // ACT
        let startable = collect_startable(&map);

        // ASSERT
        assert_eq!(startable, Vec::<String>::new());
    }

    #[test]
    fn pending_with_no_deps_is_startable() {
        // ARRANGE
        let mut map = HashMap::new();
        map.insert(
            "a".to_owned(),
            make_state(make_service("a", &[]), &Status::Pending),
        );

        // ACT
        let startable = collect_startable(&map);

        // ASSERT
        assert_eq!(startable, vec!["a".to_owned()]);
    }

    #[test]
    fn ready_service_is_not_startable() {
        // ARRANGE
        let mut map = HashMap::new();
        map.insert(
            "a".to_owned(),
            make_state(make_service("a", &[]), &Status::Ready),
        );

        // ACT
        let startable = collect_startable(&map);

        // ASSERT
        assert_eq!(startable, Vec::<String>::new());
    }

    #[test]
    fn pending_with_unmet_dep_is_not_startable() {
        // ARRANGE
        let mut map = HashMap::new();
        map.insert(
            "a".to_owned(),
            make_state(make_service("a", &[]), &Status::Pending),
        );
        map.insert(
            "b".to_owned(),
            make_state(make_service("b", &["a"]), &Status::Pending),
        );

        // ACT
        let mut startable = collect_startable(&map);
        startable.sort_unstable();

        // ASSERT
        assert_eq!(startable, vec!["a".to_owned()]);
    }

    #[test]
    fn pending_with_met_dep_is_startable() {
        // ARRANGE
        let mut map = HashMap::new();
        map.insert(
            "a".to_owned(),
            make_state(make_service("a", &[]), &Status::Ready),
        );
        map.insert(
            "b".to_owned(),
            make_state(make_service("b", &["a"]), &Status::Pending),
        );

        // ACT
        let startable = collect_startable(&map);

        // ASSERT
        assert_eq!(startable, vec!["b".to_owned()]);
    }
}
