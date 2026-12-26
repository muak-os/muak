//! Error types for supervisor configuration.

use alloc::string::String;

/// Error returned when supervisor service definitions cannot be accepted.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally ends with the module name"
)]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SupervisorError {
    /// A service definition reused a name already present in the supervisor.
    #[error("duplicate service name: {0}")]
    DuplicateService(String),
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString as _;
    use core::error::Error;

    use super::*;

    #[test]
    fn duplicate_service_error_reports_name() {
        // ARRANGE
        let error = SupervisorError::DuplicateService(String::from("apid"));

        // ACT
        let rendered = error.to_string();
        let as_error: &dyn Error = &error;

        // ASSERT
        assert_eq!(rendered, "duplicate service name: apid");
        assert_eq!(as_error.to_string(), "duplicate service name: apid");
    }
}
