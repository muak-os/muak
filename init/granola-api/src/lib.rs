//! Transport-neutral API model types and ports shared by granola and its clients.

#![warn(missing_docs)]

pub mod log;
pub mod notify;
pub mod service;

use core::str::FromStr;

/// Health status reported by a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    /// Every component reports normal operation.
    Healthy,
    /// The service runs but with reduced capability.
    Degraded,
    /// The service cannot perform its function.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_str_maps_every_variant() {
        // ARRANGE
        let cases = [
            (Health::Healthy, "healthy"),
            (Health::Degraded, "degraded"),
            (Health::Unhealthy, "unhealthy"),
        ];

        // ACT
        let rendered: Vec<&str> = cases.iter().map(|pair| pair.0.as_str()).collect();

        // ASSERT
        let expected: Vec<&str> = cases.iter().map(|pair| pair.1).collect();
        assert_eq!(rendered, expected);
    }

    #[test]
    fn from_str_roundtrips_every_variant() {
        // ARRANGE
        let healths = [Health::Healthy, Health::Degraded, Health::Unhealthy];
        let unknown = "unknown";

        // ACT
        let parsed: Vec<Result<Health, ()>> = healths
            .iter()
            .map(|health| health.as_str().parse())
            .collect();
        let rejected = unknown.parse::<Health>();

        // ASSERT
        for (health, result) in healths.iter().zip(parsed) {
            assert_eq!(result, Ok(*health));
        }
        rejected.expect_err("unknown should not parse");
    }
}
