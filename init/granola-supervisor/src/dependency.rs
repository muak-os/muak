//! Service dependency resolution.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use granola_api::service::Status;

use crate::service::{Service, State};

/// Returns true when every dependency of `service` is ready.
#[must_use = "callers need to know whether dependencies are satisfied"]
pub fn are_satisfied(service: &Service, services: &BTreeMap<String, State>) -> bool {
    service.depends_on.iter().all(|dep| {
        services
            .get(dep)
            .is_some_and(|state| state.status() == Status::Ready)
    })
}

/// Returns pending services whose dependencies are all ready, ordered by name.
#[must_use = "the startable names are queued for spawn"]
pub fn collect_startable(services: &BTreeMap<String, State>) -> Vec<String> {
    services
        .iter()
        .filter(|&(_, state)| {
            state.status() == Status::Pending && are_satisfied(state.service(), services)
        })
        .map(|(name, _)| name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

    fn make_service(name: &str, depends_on: &[&str]) -> Service {
        Service {
            name: String::from(name),
            command: String::new(),
            depends_on: depends_on.iter().map(|dep| String::from(*dep)).collect(),
        }
    }

    fn make_state(service: Service, status: Status) -> State {
        let mut state = State::new(service);
        match status {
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
        let map = BTreeMap::new();

        // ACT
        let satisfied = are_satisfied(&svc, &map);

        // ASSERT
        assert!(satisfied);
    }

    #[test]
    fn dep_ready_is_satisfied() {
        // ARRANGE
        let svc = make_service("b", &["a"]);
        let mut map = BTreeMap::new();
        map.insert(
            String::from("a"),
            make_state(make_service("a", &[]), Status::Ready),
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
        let mut map = BTreeMap::new();
        map.insert(
            String::from("a"),
            make_state(make_service("a", &[]), Status::Pending),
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
        let map = BTreeMap::new();

        // ACT
        let satisfied = are_satisfied(&svc, &map);

        // ASSERT
        assert!(!satisfied);
    }

    #[test]
    fn all_deps_must_be_ready() {
        // ARRANGE
        let svc = make_service("c", &["a", "b"]);
        let mut map = BTreeMap::new();
        map.insert(
            String::from("a"),
            make_state(make_service("a", &[]), Status::Ready),
        );
        map.insert(
            String::from("b"),
            make_state(make_service("b", &[]), Status::Pending),
        );

        // ACT
        let satisfied = are_satisfied(&svc, &map);

        // ASSERT
        assert!(!satisfied);
    }

    #[test]
    fn empty_map_returns_empty() {
        // ARRANGE
        let map = BTreeMap::new();

        // ACT
        let startable = collect_startable(&map);

        // ASSERT
        assert_eq!(startable, Vec::<String>::new());
    }

    #[test]
    fn pending_with_no_deps_is_startable() {
        // ARRANGE
        let mut map = BTreeMap::new();
        map.insert(
            String::from("a"),
            make_state(make_service("a", &[]), Status::Pending),
        );

        // ACT
        let startable = collect_startable(&map);

        // ASSERT
        assert_eq!(startable, vec![String::from("a")]);
    }

    #[test]
    fn ready_service_is_not_startable() {
        // ARRANGE
        let mut map = BTreeMap::new();
        map.insert(
            String::from("a"),
            make_state(make_service("a", &[]), Status::Ready),
        );

        // ACT
        let startable = collect_startable(&map);

        // ASSERT
        assert_eq!(startable, Vec::<String>::new());
    }

    #[test]
    fn pending_with_unmet_dep_is_not_startable() {
        // ARRANGE
        let mut map = BTreeMap::new();
        map.insert(
            String::from("a"),
            make_state(make_service("a", &[]), Status::Pending),
        );
        map.insert(
            String::from("b"),
            make_state(make_service("b", &["a"]), Status::Pending),
        );

        // ACT
        let mut startable = collect_startable(&map);
        startable.sort_unstable();

        // ASSERT
        assert_eq!(startable, vec![String::from("a")]);
    }

    #[test]
    fn pending_with_met_dep_is_startable() {
        // ARRANGE
        let mut map = BTreeMap::new();
        map.insert(
            String::from("a"),
            make_state(make_service("a", &[]), Status::Ready),
        );
        map.insert(
            String::from("b"),
            make_state(make_service("b", &["a"]), Status::Pending),
        );

        // ACT
        let startable = collect_startable(&map);

        // ASSERT
        assert_eq!(startable, vec![String::from("b")]);
    }
}
