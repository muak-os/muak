//! Service snapshot HTTP handler.

use api::error::ApiError;
use api_http::Body;
use granola_api::Health;
use granola_api::service::Status;
use granola_api_io::{Snapshot, State};
use hyper::{Response, StatusCode};
use tokio::sync::watch;

pub(crate) fn list(
    status: &watch::Receiver<Snapshot>,
    raw_query: Option<&str>,
) -> Result<Response<Body>, ApiError> {
    drop(api_http::query::Query::parse(raw_query, &[])?);
    let snapshot = status.borrow().clone();
    let mapped = snapshot.into_iter().map(state).collect();

    api_http::json_response(StatusCode::OK, &api::service::List { states: mapped })
}

fn state(owned: State) -> api::service::State {
    api::service::State {
        name: owned.name,
        status: status(owned.status),
        restarts: owned.restarts,
        pid: owned.pid,
        health: owned.health.map(health),
        last_message: owned.last_message,
    }
}

const fn status(value: Status) -> api::service::Status {
    match value {
        Status::Pending => api::service::Status::Pending,
        Status::Starting => api::service::Status::Starting,
        Status::Ready => api::service::Status::Ready,
        Status::Degraded => api::service::Status::Degraded,
        Status::Stopping => api::service::Status::Stopping,
        Status::Failed => api::service::Status::Failed,
    }
}

const fn health(value: Health) -> api::service::Health {
    match value {
        Health::Healthy => api::service::Health::Healthy,
        Health::Degraded => api::service::Health::Degraded,
        Health::Unhealthy => api::service::Health::Unhealthy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_preserves_order_pid_health_and_present_empty_message() {
        // ARRANGE
        let owned = State {
            name: "alpha".to_owned(),
            status: Status::Stopping,
            restarts: 3,
            pid: Some(42_i32),
            health: Some(Health::Degraded),
            last_message: Some(String::new()),
        };

        // ACT
        let mapped = state(owned);

        // ASSERT
        assert_eq!(
            mapped,
            api::service::State {
                name: "alpha".to_owned(),
                status: api::service::Status::Stopping,
                restarts: 3,
                pid: Some(42_i32),
                health: Some(api::service::Health::Degraded),
                last_message: Some(String::new()),
            }
        );
    }

    #[test]
    fn state_maps_every_status_and_health() {
        // ARRANGE
        let statuses = [
            (Status::Pending, api::service::Status::Pending),
            (Status::Starting, api::service::Status::Starting),
            (Status::Ready, api::service::Status::Ready),
            (Status::Degraded, api::service::Status::Degraded),
            (Status::Stopping, api::service::Status::Stopping),
            (Status::Failed, api::service::Status::Failed),
        ];
        let healths = [
            (Health::Healthy, api::service::Health::Healthy),
            (Health::Degraded, api::service::Health::Degraded),
            (Health::Unhealthy, api::service::Health::Unhealthy),
        ];

        // ACT & ASSERT
        for (source, expected) in statuses {
            let owned = State {
                name: String::new(),
                status: source,
                restarts: 0,
                pid: None,
                health: None,
                last_message: None,
            };
            assert_eq!(state(owned).status, expected);
        }

        for (source, expected) in healths {
            let owned = State {
                name: String::new(),
                status: Status::Ready,
                restarts: 0,
                pid: None,
                health: Some(source),
                last_message: None,
            };
            assert_eq!(state(owned).health, Some(expected));
        }
    }

    #[test]
    fn state_keeps_absent_message_absent() {
        // ARRANGE
        let owned = State {
            name: "beta".to_owned(),
            status: Status::Ready,
            restarts: 0,
            pid: None,
            health: None,
            last_message: None,
        };

        // ACT
        let mapped = state(owned);

        // ASSERT
        assert_eq!(mapped.last_message, None);
    }
}
