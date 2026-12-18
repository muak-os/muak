//! Backend contract and observation types for Link convergence.

/// Observed kernel state of one Link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkObservation {
    /// Whether the link exists.
    pub exists: bool,
    /// Whether the link is administratively up.
    pub admin: bool,
    /// Observed maximum transmission unit when the link exists.
    pub mtu: Option<u32>,
}

/// Error reported by a Link backend operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendError {
    detail: String,
}

impl BackendError {
    /// Builds a backend error from a description.
    #[must_use = "the error must be returned to the caller"]
    pub fn new<S: Into<String>>(detail: S) -> Self {
        Self {
            detail: detail.into(),
        }
    }

    /// Returns the error description.
    #[must_use = "callers need the error description"]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl core::fmt::Display for BackendError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.detail)
    }
}

impl core::error::Error for BackendError {}

/// Kernel backend operations required for Link convergence.
pub trait LinkBackend {
    /// Deletes the named dummy link, treating a missing link or a non-dummy interface as success.
    ///
    /// # Errors
    ///
    /// Returns [`BackendError`] when deletion fails.
    fn delete(&mut self, name: &str) -> Result<(), BackendError>;

    /// Ensures a dummy link named `name` exists.
    ///
    /// # Errors
    ///
    /// Returns [`BackendError`] when creation fails or a non-dummy interface already uses the name.
    fn ensure_dummy(&mut self, name: &str) -> Result<(), BackendError>;

    /// Observes the current state of the named dummy link, reporting a non-dummy interface as absent.
    ///
    /// # Errors
    ///
    /// Returns [`BackendError`] when observation fails.
    fn observe(&mut self, name: &str) -> Result<LinkObservation, BackendError>;

    /// Sets the maximum transmission unit of the named dummy link.
    ///
    /// # Errors
    ///
    /// Returns [`BackendError`] when the link is missing, is not dummy, or the change fails.
    fn set_mtu(&mut self, name: &str, mtu: u32) -> Result<(), BackendError>;

    /// Sets the administrative state of the named dummy link.
    ///
    /// # Errors
    ///
    /// Returns [`BackendError`] when the link is missing, is not dummy, or the change fails.
    fn set_up(&mut self, name: &str, up: bool) -> Result<(), BackendError>;
}

#[cfg(test)]
mod tests {
    use super::BackendError;

    #[test]
    fn error_displays_and_exposes_detail() {
        // ARRANGE
        let error = BackendError::new("link probe failed");

        // ACT
        let message = error.to_string();

        // ASSERT
        assert_eq!(error.detail(), "link probe failed");
        assert_eq!(message, "link probe failed");
    }
}
