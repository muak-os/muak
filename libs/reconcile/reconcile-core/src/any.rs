//! Type erasure boundary for heterogeneous resources.

use alloc::boxed::Box;
use core::any::Any;

use crate::key::Key;
use crate::meta::Meta;
use crate::resource::Resource;

/// Implements [`ErasedResource`] for a [`Resource`](crate::resource::Resource) type.
///
/// `$ty` must be a concrete `Send + Sync` type without generic parameters.
#[macro_export]
macro_rules! impl_any_resource {
    ($ty:ty) => {
        impl $crate::any::ErasedResource for $ty {
            fn key(&self) -> &$crate::key::Key {
                &<$ty as $crate::resource::Resource>::meta(self).key
            }

            fn meta(&self) -> &$crate::meta::Meta {
                <$ty as $crate::resource::Resource>::meta(self)
            }

            fn meta_mut(&mut self) -> &mut $crate::meta::Meta {
                <$ty as $crate::resource::Resource>::meta_mut(self)
            }

            fn as_any(&self) -> &dyn ::core::any::Any {
                self
            }

            fn as_any_mut(&mut self) -> &mut dyn ::core::any::Any {
                self
            }

            fn spec_any(&self) -> &dyn ::core::any::Any {
                <$ty as $crate::resource::Resource>::spec(self)
            }

            fn status_any(&self) -> &dyn ::core::any::Any {
                <$ty as $crate::resource::Resource>::status(self)
            }

            fn status_any_mut(&mut self) -> &mut dyn ::core::any::Any {
                <$ty as $crate::resource::Resource>::status_mut(self)
            }

            fn clone_box(&self) -> $crate::any::BoxedResource {
                $crate::any::clone_erased(self)
            }
        }
    };
}

/// Boxed erased resource used at the store and API boundary.
#[doc(hidden)]
pub type BoxedResource = Box<dyn ErasedResource>;

/// Object-safe view of a [`Resource`].
///
/// Implementors must be `Send + Sync` and must not have generic parameters, so
/// store snapshots can cross controller threads.
pub trait ErasedResource: Send + Sync + 'static {
    /// Returns the concrete resource as [`Any`].
    fn as_any(&self) -> &dyn Any;

    /// Returns the concrete resource as [`Any`] mutably.
    fn as_any_mut(&mut self) -> &mut dyn Any;

    /// Clones the resource into a fresh box.
    fn clone_box(&self) -> Box<dyn ErasedResource>;

    /// Returns the resource key.
    fn key(&self) -> &Key;

    /// Returns the resource metadata.
    fn meta(&self) -> &Meta;

    /// Returns the resource metadata mutably.
    fn meta_mut(&mut self) -> &mut Meta;

    /// Returns the concrete spec as [`Any`].
    fn spec_any(&self) -> &dyn Any;

    /// Returns the concrete status as [`Any`].
    fn status_any(&self) -> &dyn Any;

    /// Returns the concrete status as [`Any`] mutably.
    fn status_any_mut(&mut self) -> &mut dyn Any;
}

/// Builds and updates type-erased resources for a concrete kind.
pub trait Factory: Resource + ErasedResource {
    /// Builds a resource from metadata and a type-erased spec.
    fn make(meta: Meta, spec: &dyn Any) -> Option<Box<dyn ErasedResource>>;

    /// Replaces the spec in place, returning whether it changed.
    ///
    /// This mutates `resource` directly, so callers must pass a candidate copy
    /// and never a stored resource. The store clones the stored resource first
    /// and only commits the candidate once the whole apply succeeds.
    fn set_spec(resource: &mut dyn ErasedResource, spec: &dyn Any) -> Option<bool>;

    /// Replaces the status in place.
    fn set_status(resource: &mut dyn ErasedResource, status: &dyn Any) -> Option<()>;
}

impl<T: Resource + ErasedResource> Factory for T {
    fn make(meta: Meta, spec: &dyn Any) -> Option<Box<dyn ErasedResource>> {
        let spec = spec.downcast_ref::<T::Spec>()?.clone();
        Some(Box::new(T::new(meta, spec, T::Status::default())))
    }

    fn set_spec(resource: &mut dyn ErasedResource, spec: &dyn Any) -> Option<bool> {
        let resource = resource.as_any_mut().downcast_mut::<T>()?;
        let spec = spec.downcast_ref::<T::Spec>()?;
        let changed = resource.spec() != spec;
        *resource.spec_mut() = spec.clone();
        Some(changed)
    }

    fn set_status(resource: &mut dyn ErasedResource, status: &dyn Any) -> Option<()> {
        let resource = resource.as_any_mut().downcast_mut::<T>()?;
        let status = status.downcast_ref::<T::Status>()?;
        *resource.status_mut() = status.clone();
        Some(())
    }
}

/// Clones a resource into a boxed [`ErasedResource`].
#[doc(hidden)]
pub fn clone_erased<T: ErasedResource + Clone>(value: &T) -> Box<dyn ErasedResource> {
    Box::new(value.clone())
}
