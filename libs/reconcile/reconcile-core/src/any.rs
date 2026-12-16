//! Type erasure boundary for heterogeneous resources.

use alloc::boxed::Box;
use core::any::Any;

use crate::key::Key;
use crate::meta::Meta;
use crate::resource::Resource;

/// Implements [`ErasedResource`] for a concrete `Send + Sync` [`Resource`](crate::resource::Resource) type.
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

            fn spec_any(&self) -> &(dyn ::core::any::Any + Send + Sync) {
                <$ty as $crate::resource::Resource>::spec(self)
            }

            fn status_any(&self) -> &(dyn ::core::any::Any + Send + Sync) {
                <$ty as $crate::resource::Resource>::status(self)
            }

            fn status_any_mut(&mut self) -> &mut (dyn ::core::any::Any + Send + Sync) {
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

/// Object-safe view of a [`Resource`] that only `Send + Sync` types without generic parameters implement, so snapshots cross controller threads.
pub trait ErasedResource: Send + Sync + 'static {
    /// Returns the concrete resource as [`Any`].
    fn as_any(&self) -> &dyn Any;

    /// Returns the concrete resource as [`Any`] mutably.
    fn as_any_mut(&mut self) -> &mut dyn Any;

    /// Clones the resource into a fully independent box, since the store mutates the copy.
    fn clone_box(&self) -> Box<dyn ErasedResource>;

    /// Returns the resource key.
    fn key(&self) -> &Key;

    /// Returns the resource metadata.
    fn meta(&self) -> &Meta;

    /// Returns the resource metadata mutably.
    fn meta_mut(&mut self) -> &mut Meta;

    /// Returns the concrete spec as [`Any`].
    fn spec_any(&self) -> &(dyn Any + Send + Sync);

    /// Returns the concrete status as [`Any`].
    fn status_any(&self) -> &(dyn Any + Send + Sync);

    /// Returns the concrete status as [`Any`] mutably.
    fn status_any_mut(&mut self) -> &mut (dyn Any + Send + Sync);
}

/// Builds and updates type-erased resources for a concrete kind.
pub trait Factory: Resource + ErasedResource {
    /// Builds a resource from metadata and a type-erased spec.
    fn make(meta: Meta, spec: &(dyn Any + Send + Sync)) -> Option<Box<dyn ErasedResource>>;

    /// Replaces the spec in place.
    fn set_spec(resource: &mut dyn ErasedResource, spec: &(dyn Any + Send + Sync)) -> Option<()>;

    /// Replaces the status in place.
    fn set_status(
        resource: &mut dyn ErasedResource,
        status: &(dyn Any + Send + Sync),
    ) -> Option<()>;

    /// Reports whether the spec differs from the stored one, or `None` on a type mismatch.
    fn spec_changed(resource: &dyn ErasedResource, spec: &(dyn Any + Send + Sync)) -> Option<bool>;

    /// Reports whether the status differs from the stored one, or `None` on a type mismatch.
    fn status_changed(
        resource: &dyn ErasedResource,
        status: &(dyn Any + Send + Sync),
    ) -> Option<bool>;
}

impl<T: Resource + ErasedResource> Factory for T {
    fn make(meta: Meta, spec: &(dyn Any + Send + Sync)) -> Option<Box<dyn ErasedResource>> {
        let spec = spec.downcast_ref::<T::Spec>()?.clone();

        Some(Box::new(T::new(meta, spec, T::Status::default())))
    }

    fn set_spec(resource: &mut dyn ErasedResource, spec: &(dyn Any + Send + Sync)) -> Option<()> {
        let resource = resource.as_any_mut().downcast_mut::<T>()?;
        let spec = spec.downcast_ref::<T::Spec>()?;
        *resource.spec_mut() = spec.clone();

        Some(())
    }

    fn set_status(
        resource: &mut dyn ErasedResource,
        status: &(dyn Any + Send + Sync),
    ) -> Option<()> {
        let resource = resource.as_any_mut().downcast_mut::<T>()?;
        let status = status.downcast_ref::<T::Status>()?;
        *resource.status_mut() = status.clone();

        Some(())
    }

    fn spec_changed(resource: &dyn ErasedResource, spec: &(dyn Any + Send + Sync)) -> Option<bool> {
        let resource = resource.as_any().downcast_ref::<T>()?;
        let spec = spec.downcast_ref::<T::Spec>()?;

        Some(resource.spec() != spec)
    }

    fn status_changed(
        resource: &dyn ErasedResource,
        status: &(dyn Any + Send + Sync),
    ) -> Option<bool> {
        let resource = resource.as_any().downcast_ref::<T>()?;
        let status = status.downcast_ref::<T::Status>()?;

        Some(resource.status() != status)
    }
}

/// Clones a resource into a boxed [`ErasedResource`].
#[doc(hidden)]
pub fn clone_erased<T: ErasedResource + Clone>(value: &T) -> Box<dyn ErasedResource> {
    Box::new(value.clone())
}
