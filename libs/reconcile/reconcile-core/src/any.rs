//! Type erasure boundary for heterogeneous resources.

use alloc::boxed::Box;
use core::any::Any;

use crate::key::Key;
use crate::meta::Meta;

/// Implements [`ErasedResource`] for a [`Resource`](crate::resource::Resource) type.
///
/// `$ty` must be a concrete type without generic parameters.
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

/// Object-safe view of a [`Resource`](crate::resource::Resource).
pub trait ErasedResource: 'static {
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

/// Clones a resource into a boxed [`ErasedResource`].
#[doc(hidden)]
pub fn clone_erased<T: ErasedResource + Clone>(value: &T) -> Box<dyn ErasedResource> {
    Box::new(value.clone())
}
