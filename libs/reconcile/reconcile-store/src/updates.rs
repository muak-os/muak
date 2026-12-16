//! Status writes sent by controllers.

use core::any::Any;
use core::fmt;

use reconcile_core::meta::Generation;

/// Status write tagged with the generation the controller observed.
pub struct StatusUpdate {
    /// Generation the controller observed before writing the status.
    pub observed_generation: Generation,
    /// Type-erased status, downcast once by the store.
    pub status: Box<dyn Any + Send + Sync>,
}

impl StatusUpdate {
    /// Builds a status update from its parts.
    #[must_use = "the update must be written to a store"]
    pub fn new<S: Any + Send + Sync>(observed_generation: Generation, status: S) -> Self {
        Self {
            observed_generation,
            status: Box::new(status),
        }
    }
}

impl fmt::Debug for StatusUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StatusUpdate")
            .field("observed_generation", &self.observed_generation)
            .finish_non_exhaustive()
    }
}
