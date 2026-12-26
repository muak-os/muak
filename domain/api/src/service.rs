//! Service status and health model types.

use core::fmt;
use core::str::FromStr;

use serde::{Deserialize, Serialize};

/// Health status reported by a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    /// Every component reports normal operation.
    Healthy,
    /// Service runs with reduced capability.
    Degraded,
    /// Service cannot perform its function.
    Unhealthy,
}

impl Health {
    /// Returns the wire representation of this health value.
    #[must_use = "callers need the wire string to report health"]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Unhealthy => "unhealthy",
        }
    }
}

impl FromStr for Health {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "healthy" => Ok(Self::Healthy),
            "degraded" => Ok(Self::Degraded),
            "unhealthy" => Ok(Self::Unhealthy),
            _ => Err(()),
        }
    }
}

/// Lifecycle state of a supervised service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Accepted but not yet started.
    Pending,
    /// Spawned and initializing.
    Starting,
    /// Running and accepting work.
    Ready,
    /// Running with reduced capability.
    Degraded,
    /// Shutting down.
    Stopping,
    /// Exited or failed to become ready.
    Failed,
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let wire = match *self {
            Self::Pending => "pending",
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::Degraded => "degraded",
            Self::Stopping => "stopping",
            Self::Failed => "failed",
        };
        f.write_str(wire)
    }
}

/// Live read model of a single supervised service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Name of the service.
    pub name: String,
    /// Current lifecycle state.
    pub status: Status,
    /// Number of restarts observed so far.
    pub restarts: u32,
    /// Process identifier while the service runs.
    pub pid: Option<i32>,
    /// Last health reported by the service, when it reports one.
    pub health: Option<Health>,
    /// Last status message reported by the service, when it reports one.
    pub last_message: Option<String>,
}

/// Ordered list of supervised service states.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// Service states in supervisor order.
    pub states: Vec<State>,
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    use super::{Health, List, State, Status};

    fn roundtrip<T>(value: &T)
    where
        T: Serialize + DeserializeOwned + PartialEq + core::fmt::Debug,
    {
        let json = serde_json::to_string(value).expect("serializes value");
        let decoded: T = serde_json::from_str(&json).expect("deserializes value");
        assert_eq!(&decoded, value, "roundtrip must preserve value");
    }

    #[test]
    fn health_as_str_and_from_str_roundtrip() {
        // ARRANGE
        let cases = [
            (Health::Healthy, "healthy"),
            (Health::Degraded, "degraded"),
            (Health::Unhealthy, "unhealthy"),
        ];

        // ACT
        let rendered: Vec<&str> = cases.iter().map(|pair| pair.0.as_str()).collect();
        let parsed: Vec<Result<Health, ()>> =
            cases.iter().map(|pair| pair.1.parse::<Health>()).collect();
        let rejected = "unknown".parse::<Health>();

        // ASSERT
        let expected: Vec<&str> = cases.iter().map(|pair| pair.1).collect();
        assert_eq!(rendered, expected);
        for ((health, _), result) in cases.iter().copied().zip(parsed) {
            assert_eq!(result, Ok(health));
        }
        assert_eq!(rejected, Err(()));
    }

    #[test]
    fn status_display_maps_every_variant() {
        // ARRANGE
        let cases = [
            (Status::Pending, "pending"),
            (Status::Starting, "starting"),
            (Status::Ready, "ready"),
            (Status::Degraded, "degraded"),
            (Status::Stopping, "stopping"),
            (Status::Failed, "failed"),
        ];

        // ACT
        let rendered: Vec<String> = cases.iter().map(|pair| pair.0.to_string()).collect();

        // ASSERT
        let expected: Vec<String> = cases.iter().map(|pair| pair.1.to_owned()).collect();
        assert_eq!(rendered, expected);
    }

    #[test]
    fn service_types_roundtrip_and_accept_optional_absent_or_null() {
        // ARRANGE
        let full = State {
            name: "granola".to_owned(),
            status: Status::Ready,
            restarts: 2_u32,
            pid: Some(123_i32),
            health: Some(Health::Healthy),
            last_message: Some("ready".to_owned()),
        };
        let list = List {
            states: vec![full.clone()],
        };

        // ACT
        let present = serde_json::from_value::<State>(json!({
            "name": "granola",
            "status": "ready",
            "restarts": 2_u32,
            "pid": 123_i32,
            "health": "healthy",
            "last_message": "ready",
            "future": true
        }))
        .expect("deserializes present optionals");
        let absent = serde_json::from_value::<State>(json!({
            "name": "granola",
            "status": "ready",
            "restarts": 2_u32
        }))
        .expect("deserializes absent optionals");
        let null = serde_json::from_value::<State>(json!({
            "name": "granola",
            "status": "ready",
            "restarts": 2_u32,
            "pid": null,
            "health": null,
            "last_message": null
        }))
        .expect("deserializes null optionals");
        let list_json = serde_json::to_value(&list).expect("serializes service list");
        let with_unknown: List = serde_json::from_value(json!({
            "states": [{
                "name": "granola",
                "status": "ready",
                "restarts": 2_u32,
                "pid": 123_i32,
                "health": "healthy",
                "last_message": "ready"
            }],
            "extra": 1_i32
        }))
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(present, full);
        assert_eq!(
            absent,
            State {
                name: "granola".to_owned(),
                status: Status::Ready,
                restarts: 2_u32,
                pid: None,
                health: None,
                last_message: None,
            }
        );
        assert_eq!(null, absent);
        assert_eq!(
            list_json,
            json!({
                "states": [{
                    "name": "granola",
                    "status": "ready",
                    "restarts": 2_u32,
                    "pid": 123_i32,
                    "health": "healthy",
                    "last_message": "ready"
                }]
            })
        );
        assert_eq!(with_unknown.states.len(), 1);
        roundtrip(&full);
        roundtrip(&list);
    }

    #[test]
    fn service_enums_use_snake_case_names() {
        // ARRANGE
        let health = [
            (Health::Healthy, json!("healthy")),
            (Health::Degraded, json!("degraded")),
            (Health::Unhealthy, json!("unhealthy")),
        ];
        let status = [
            (Status::Pending, json!("pending")),
            (Status::Starting, json!("starting")),
            (Status::Ready, json!("ready")),
            (Status::Degraded, json!("degraded")),
            (Status::Stopping, json!("stopping")),
            (Status::Failed, json!("failed")),
        ];

        // ACT
        for (value, expected) in health {
            // ASSERT
            assert_eq!(
                serde_json::to_value(value).expect("serializes health"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<Health>(expected).expect("deserializes health"),
                value
            );
        }
        for (value, expected) in status {
            // ASSERT
            assert_eq!(
                serde_json::to_value(value).expect("serializes status"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<Status>(expected).expect("deserializes status"),
                value
            );
        }
    }
}
