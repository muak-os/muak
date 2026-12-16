//! Type-erased desired document accepted by the store.

use core::any::Any;
use core::fmt;

use reconcile_core::key::{ApiVersion, Kind, Name};

/// Desired state of a resource, as written by a client.
pub struct Document {
    /// API version the document is written against.
    pub api_version: ApiVersion,
    /// Kind of the resource.
    pub kind: Kind,
    /// Name of the resource.
    pub name: Name,
    /// Type-erased spec, downcast once by the store.
    pub spec: Box<dyn Any + Send + Sync>,
}

impl Document {
    /// Builds a document from its parts.
    #[must_use = "the document must be applied to a store"]
    pub fn new<S: Any + Send + Sync>(
        api_version: ApiVersion,
        kind: Kind,
        name: Name,
        spec: S,
    ) -> Self {
        Self {
            api_version,
            kind,
            name,
            spec: Box::new(spec),
        }
    }
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("api_version", &self.api_version)
            .field("kind", &self.kind)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}
