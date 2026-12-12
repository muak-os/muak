//! Type-erased read views of stored resources.

use core::any::Any;
use core::fmt;

use reconcile_core::any::ErasedResource;
use reconcile_core::key::Key;
use reconcile_core::meta::Meta;

/// Read-only, type-erased view of a stored resource.
pub struct ResourceView {
    resource: Box<dyn ErasedResource>,
}

impl ResourceView {
    /// Wraps a type-erased resource in a view.
    #[must_use = "the view must be stored or used"]
    pub fn new(resource: Box<dyn ErasedResource>) -> Self {
        Self { resource }
    }

    /// Returns the resource key.
    #[must_use = "callers need the key"]
    pub fn key(&self) -> &Key {
        self.resource.key()
    }

    /// Returns the resource metadata.
    #[must_use = "callers need the metadata"]
    pub fn meta(&self) -> &Meta {
        self.resource.meta()
    }

    /// Returns the type-erased spec.
    #[must_use = "callers need the spec"]
    pub fn spec(&self) -> &(dyn Any + Send + Sync) {
        self.resource.spec_any()
    }

    /// Returns the type-erased status.
    #[must_use = "callers need the status"]
    pub fn status(&self) -> &(dyn Any + Send + Sync) {
        self.resource.status_any()
    }
}

impl Clone for ResourceView {
    fn clone(&self) -> Self {
        Self {
            resource: self.resource.clone_box(),
        }
    }
}

impl fmt::Debug for ResourceView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResourceView")
            .field("key", self.key())
            .finish_non_exhaustive()
    }
}
