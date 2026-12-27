//! Service snapshot HTTP handler.

use api::endpoint::Endpoint;
use api::error::ApiError;
use api::service::{Health as ApiHealth, List as ApiList, State as ApiState, Status as ApiStatus};
use api_http::body::Body;
use api_http::query::Query;
use granola_api::Health;
use granola_api::service::Status;
use granola_api_io::{Snapshot, State};
use hyper::{Response, StatusCode};
use tokio::sync::watch;

pub(crate) fn list(
    status: &watch::Receiver<Snapshot>,
    raw_query: Option<&str>,
) -> Result<Response<Body>, ApiError> {
    drop(Query::parse(raw_query, Endpoint::Services.allowed_query())?);
    let snapshot = status.borrow().clone();
    let mapped = snapshot.into_iter().map(state).collect();

    api_http::json::response(StatusCode::OK, &ApiList { states: mapped })
}

fn state(owned: State) -> ApiState {
    ApiState {
        name: owned.name,
        status: status(owned.status),
        restarts: owned.restarts,
        pid: owned.pid,
        health: owned.health.map(health),
        last_message: owned.last_message,
    }
}

const fn status(value: Status) -> ApiStatus {
    match value {
        Status::Pending => ApiStatus::Pending,
        Status::Starting => ApiStatus::Starting,
        Status::Ready => ApiStatus::Ready,
        Status::Degraded => ApiStatus::Degraded,
        Status::Stopping => ApiStatus::Stopping,
        Status::Failed => ApiStatus::Failed,
    }
}

const fn health(value: Health) -> ApiHealth {
    match value {
        Health::Healthy => ApiHealth::Healthy,
        Health::Degraded => ApiHealth::Degraded,
        Health::Unhealthy => ApiHealth::Unhealthy,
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
            ApiState {
                name: "alpha".to_owned(),
                status: ApiStatus::Stopping,
                restarts: 3,
                pid: Some(42_i32),
                health: Some(ApiHealth::Degraded),
                last_message: Some(String::new()),
            }
        );
    }

    #[test]
    fn state_maps_every_status_and_health() {
        // ARRANGE
        let statuses = [
            (Status::Pending, ApiStatus::Pending),
            (Status::Starting, ApiStatus::Starting),
            (Status::Ready, ApiStatus::Ready),
            (Status::Degraded, ApiStatus::Degraded),
            (Status::Stopping, ApiStatus::Stopping),
            (Status::Failed, ApiStatus::Failed),
        ];
        let healths = [
            (Health::Healthy, ApiHealth::Healthy),
            (Health::Degraded, ApiHealth::Degraded),
            (Health::Unhealthy, ApiHealth::Unhealthy),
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
