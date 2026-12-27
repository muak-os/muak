//! Failures carrying the process exit status a command reports.

/// Failure carrying the process exit status it must report.
#[derive(Debug)]
pub struct Failure {
    code: i32,
    message: String,
}

impl Failure {
    /// Creates a usage or configuration failure, reported as exit code 2.
    pub(crate) fn usage(message: impl Into<String>) -> Self {
        Self {
            code: 2,
            message: message.into(),
        }
    }

    /// Creates a refused preflight check, reported as exit code 3.
    pub(crate) fn preflight(message: impl Into<String>) -> Self {
        Self {
            code: 3,
            message: message.into(),
        }
    }

    /// Creates a failure for a destructive command that could not obtain consent,
    /// reported as exit code 4 by every prompting command (wipe, reset, shutdown).
    pub(crate) fn declined(message: impl Into<String>) -> Self {
        Self {
            code: 4,
            message: message.into(),
        }
    }

    /// Creates a failure after writes started, reported as exit code 5.
    pub(crate) fn incomplete(message: impl Into<String>) -> Self {
        Self {
            code: 5,
            message: message.into(),
        }
    }

    /// Returns the process exit status of this failure.
    #[must_use = "the exit status must be checked"]
    pub const fn code(&self) -> i32 {
        self.code
    }
}

impl core::fmt::Display for Failure {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.message)
    }
}

impl core::error::Error for Failure {}
