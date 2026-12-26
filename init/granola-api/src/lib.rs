//! No std, safe, sans-io, allocation-free API models shared by granola and its clients.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod log;
pub mod notify;
pub mod service;

use core::error::Error;
use core::fmt;
use core::str::FromStr;

#[cfg(test)]
extern crate alloc;
#[cfg(test)]
extern crate std;

/// Health status reported by a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

impl fmt::Display for Health {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Health {
    type Err = ParseHealthError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "healthy" => Ok(Self::Healthy),
            "degraded" => Ok(Self::Degraded),
            "unhealthy" => Ok(Self::Unhealthy),
            _ => Err(ParseHealthError),
        }
    }
}

/// Error returned when a health wire string is not recognized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseHealthError;

impl fmt::Display for ParseHealthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unknown health value")
    }
}

impl Error for ParseHealthError {}

#[cfg(test)]
mod tests {
    use alloc::string::ToString as _;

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
        let rendered: [&str; 3] = cases.map(|pair| pair.0.as_str());

        // ASSERT
        assert_eq!(rendered, cases.map(|pair| pair.1));
    }

    #[test]
    fn display_matches_as_str() {
        // ARRANGE
        let healths = [Health::Healthy, Health::Degraded, Health::Unhealthy];

        // ACT & ASSERT
        for health in healths {
            assert_eq!(health.to_string(), health.as_str());
        }
    }

    #[test]
    fn from_str_roundtrips_every_variant() {
        // ARRANGE
        let healths = [Health::Healthy, Health::Degraded, Health::Unhealthy];

        // ACT
        let parsed: [Result<Health, ParseHealthError>; 3] =
            healths.map(|health| health.as_str().parse());

        // ASSERT
        for (health, result) in healths.into_iter().zip(parsed) {
            assert_eq!(result, Ok(health));
        }
    }

    #[test]
    fn from_str_rejects_unknown_text() {
        // ARRANGE
        let unknown = "unknown";

        // ACT
        let rejected = unknown.parse::<Health>();

        // ASSERT
        assert_eq!(rejected, Err(ParseHealthError));
    }

    #[test]
    fn parse_error_display_and_error_trait() {
        // ARRANGE
        let error = ParseHealthError;

        // ACT
        let rendered = error.to_string();
        let as_error: &dyn Error = &error;

        // ASSERT
        assert_eq!(rendered, "unknown health value");
        assert_eq!(as_error.to_string(), "unknown health value");
    }
}
