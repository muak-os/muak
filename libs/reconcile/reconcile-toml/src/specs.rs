//! Decoder contract for concrete resource specs.

use alloc::boxed::Box;
use core::any::{Any, TypeId};

use reconcile_core::definition::ValidationErrors;

/// Decodes a TOML table into a concrete spec value.
pub trait SpecDecoder: Sync {
    /// Decodes a spec table.
    ///
    /// # Errors
    ///
    /// Returns [`ValidationErrors`] when one or more fields are missing or invalid.
    fn decode(&self, table: &toml::Table) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors>;

    /// Returns the type identifier of the decoded spec.
    fn type_id(&self) -> TypeId;
}
