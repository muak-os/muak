//! Status row projection for the supervisor read model.

use alloc::collections::BTreeMap;
use alloc::string::String;

use granola_api::service::State as ApiState;

use crate::service::State;

/// Projects services into name-sorted borrowed status rows.
#[must_use = "the status rows are the supervisor read model"]
pub fn rows(services: &BTreeMap<String, State>) -> impl Iterator<Item = ApiState<'_>> + '_ {
    services
        .iter()
        .map(|(name, state)| row(name.as_str(), state))
}

fn row<'a>(name: &'a str, state: &'a State) -> ApiState<'a> {
    let last_status = state.last_status();

    ApiState {
        name,
        status: state.status(),
        restarts: state.restart_count(),
        pid: state.pid(),
        health: last_status.map(|(_, health)| health),
        last_message: last_status.map(|(text, _)| text),
    }
}

#[cfg(test)]
mod tests {
    use alloc::collections::BTreeMap;
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    use granola_api::Health;
    use granola_api::service::Status;

    use super::*;
    use crate::service::Service;

    fn make_service(name: &str) -> Service {
        Service {
            name: String::from(name),
            command: String::new(),
            depends_on: Vec::new(),
        }
    }

    fn make_services() -> BTreeMap<String, State> {
        let mut beta = State::new(make_service("beta"));
        beta.mark_ready();
        beta.restart_count = 2;
        beta.pid = Some(42_i32);
        beta.last_status = Some((String::from("ready to serve"), Health::Healthy));

        let mut alpha = State::new(make_service("alpha"));
        alpha.fail();

        let mut services = BTreeMap::new();
        services.insert(String::from("beta"), beta);
        services.insert(String::from("alpha"), alpha);

        services
    }

    #[test]
    fn rows_sort_by_name_and_report_state() {
        // ARRANGE
        let services = make_services();

        // ACT
        let projected = rows(&services).collect::<Vec<_>>();

        // ASSERT
        assert_eq!(
            projected,
            vec![
                ApiState {
                    name: "alpha",
                    status: Status::Failed,
                    restarts: 0,
                    pid: None,
                    health: None,
                    last_message: None,
                },
                ApiState {
                    name: "beta",
                    status: Status::Ready,
                    restarts: 2,
                    pid: Some(42_i32),
                    health: Some(Health::Healthy),
                    last_message: Some("ready to serve"),
                },
            ]
        );
    }

    #[test]
    fn rows_detect_changed_health_and_message() {
        // ARRANGE
        let mut services = make_services();
        services.get_mut("beta").expect("beta exists").last_status =
            Some((String::from("syncing"), Health::Degraded));

        // ACT
        let projected = rows(&services).collect::<Vec<_>>();

        // ASSERT
        assert_eq!(
            projected[1],
            ApiState {
                name: "beta",
                status: Status::Ready,
                restarts: 2,
                pid: Some(42_i32),
                health: Some(Health::Degraded),
                last_message: Some("syncing"),
            }
        );
    }

    #[test]
    fn rows_preserve_present_empty_last_message() {
        // ARRANGE
        let mut services = make_services();
        services.get_mut("beta").expect("beta exists").last_status =
            Some((String::new(), Health::Healthy));

        // ACT
        let projected = rows(&services).collect::<Vec<_>>();

        // ASSERT
        assert_eq!(projected[1].last_message, Some(""));
        assert_eq!(projected[1].health, Some(Health::Healthy));
    }
}
