//! Definition constructors, builders, accessors and hook dispatch.

use alloc::boxed::Box;
use core::any::{Any, TypeId};

use super::{Cardinality, Definition, PrintColumn, ValidationContext, ValidationErrors};
use crate::any::{ErasedResource, Factory};
use crate::condition;
use crate::key::{ApiVersion, Kind};
use crate::meta::Meta;
use crate::spec::Conditioned;

impl Definition {
    /// Builds a definition deriving its type-erased hooks from `T`.
    #[must_use = "the definition must be stored in a registry"]
    pub const fn for_resource<T: Factory>(
        api_version: ApiVersion,
        kind: Kind,
        plural: &'static str,
        singular: &'static str,
        validate: fn(&(dyn Any + Send + Sync), &ValidationContext) -> Result<(), ValidationErrors>,
    ) -> Self {
        Self {
            api_version,
            kind,
            plural,
            singular,
            short_names: &[],
            print_columns: &[],
            status: false,
            deprecated: false,
            cardinality: Cardinality::Many,
            spec_type: TypeId::of::<T::Spec>(),
            status_type: TypeId::of::<T::Status>(),
            make: <T as Factory>::make,
            spec_changed: <T as Factory>::spec_changed,
            status_changed: <T as Factory>::status_changed,
            set_spec: <T as Factory>::set_spec,
            set_status: <T as Factory>::set_status,
            validate,
            conditions: no_conditions,
        }
    }

    /// Builds a definition whose `conditions` hook reads the status of `T`.
    #[must_use = "the definition must be stored in a registry"]
    pub const fn for_conditioned<T: Factory>(
        api_version: ApiVersion,
        kind: Kind,
        plural: &'static str,
        singular: &'static str,
        validate: fn(&(dyn Any + Send + Sync), &ValidationContext) -> Result<(), ValidationErrors>,
    ) -> Self
    where
        T::Status: Conditioned,
    {
        let mut definition = Self::for_resource::<T>(api_version, kind, plural, singular, validate);
        definition.conditions = status_conditions::<T::Status>;

        definition
    }

    /// Sets the short names accepted by the CLI.
    #[must_use = "the definition must be stored in a registry"]
    pub const fn with_short_names(mut self, short_names: &'static [&'static str]) -> Self {
        self.short_names = short_names;

        self
    }

    /// Sets the columns rendered by the CLI.
    #[must_use = "the definition must be stored in a registry"]
    pub const fn with_columns(mut self, print_columns: &'static [PrintColumn]) -> Self {
        self.print_columns = print_columns;

        self
    }

    /// Marks the kind as exposing a status subresource.
    #[must_use = "the definition must be stored in a registry"]
    pub const fn with_status(mut self) -> Self {
        self.status = true;

        self
    }

    /// Marks the kind as deprecated, a flag reserved and inert in this slice.
    #[must_use = "the definition must be stored in a registry"]
    pub const fn with_deprecated(mut self) -> Self {
        self.deprecated = true;

        self
    }

    /// Sets how many documents of the kind a source file may declare.
    #[must_use = "the definition must be stored in a registry"]
    pub const fn with_cardinality(mut self, cardinality: Cardinality) -> Self {
        self.cardinality = cardinality;

        self
    }

    /// Returns the API version the kind is registered under.
    #[must_use = "callers need the API version"]
    pub const fn api_version(&self) -> ApiVersion {
        self.api_version
    }

    /// Returns the kind name.
    #[must_use = "callers need the kind"]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// Returns the plural name used in documents and CLI paths.
    #[must_use = "callers need the plural name"]
    pub const fn plural(&self) -> &'static str {
        self.plural
    }

    /// Returns the singular name used in documents and CLI paths.
    #[must_use = "callers need the singular name"]
    pub const fn singular(&self) -> &'static str {
        self.singular
    }

    /// Returns the additional short names accepted by the CLI.
    #[must_use = "callers need the short names"]
    pub const fn short_names(&self) -> &'static [&'static str] {
        self.short_names
    }

    /// Returns the columns rendered by the CLI.
    #[must_use = "callers need the print columns"]
    pub const fn print_columns(&self) -> &'static [PrintColumn] {
        self.print_columns
    }

    /// Returns whether the kind exposes a status subresource.
    #[must_use = "callers need the status flag"]
    pub const fn status(&self) -> bool {
        self.status
    }

    /// Returns whether the kind is deprecated, a flag reserved and inert in this slice.
    #[must_use = "callers need the deprecation flag"]
    pub const fn deprecated(&self) -> bool {
        self.deprecated
    }

    /// Returns how many documents of the kind a source file may declare.
    #[must_use = "callers need the cardinality"]
    pub const fn cardinality(&self) -> Cardinality {
        self.cardinality
    }

    /// Returns the type identifier of the concrete spec.
    #[must_use = "callers need the type identifier"]
    pub const fn spec_type(&self) -> TypeId {
        self.spec_type
    }

    /// Returns the type identifier of the concrete status.
    #[must_use = "callers need the type identifier"]
    pub const fn status_type(&self) -> TypeId {
        self.status_type
    }

    /// Builds a new resource from metadata and a type-erased spec.
    #[must_use = "the resource must be stored or used"]
    pub fn make(
        &self,
        meta: Meta,
        spec: &(dyn Any + Send + Sync),
    ) -> Option<Box<dyn ErasedResource>> {
        (self.make)(meta, spec)
    }

    /// Reports whether the spec differs from the stored one.
    #[must_use = "the caller needs the comparison answer"]
    pub fn spec_changed(
        &self,
        resource: &dyn ErasedResource,
        spec: &(dyn Any + Send + Sync),
    ) -> Option<bool> {
        (self.spec_changed)(resource, spec)
    }

    /// Reports whether the status differs from the stored one, or `None` on a type mismatch.
    #[must_use = "the caller needs the comparison answer"]
    pub fn status_changed(
        &self,
        resource: &dyn ErasedResource,
        status: &(dyn Any + Send + Sync),
    ) -> Option<bool> {
        (self.status_changed)(resource, status)
    }

    /// Replaces the spec in place.
    #[must_use = "callers need to know whether the type matched"]
    pub fn set_spec(
        &self,
        resource: &mut dyn ErasedResource,
        spec: &(dyn Any + Send + Sync),
    ) -> Option<()> {
        (self.set_spec)(resource, spec)
    }

    /// Replaces the status in place.
    #[must_use = "callers need to know whether the type matched"]
    pub fn set_status(
        &self,
        resource: &mut dyn ErasedResource,
        status: &(dyn Any + Send + Sync),
    ) -> Option<()> {
        (self.set_status)(resource, status)
    }

    /// Runs the validator against the concrete spec.
    ///
    /// # Errors
    ///
    /// Returns every validator failure when the spec is rejected.
    pub fn validate(
        &self,
        spec: &(dyn Any + Send + Sync),
        context: &ValidationContext,
    ) -> Result<(), ValidationErrors> {
        (self.validate)(spec, context)
    }

    /// Returns the condition set of a conditioned status.
    #[must_use = "the conditions must be inspected"]
    pub fn conditions<'a>(
        &self,
        status: &'a (dyn Any + Send + Sync),
    ) -> Option<&'a condition::Set> {
        (self.conditions)(status)
    }
}

const fn no_conditions(_status: &(dyn Any + Send + Sync)) -> Option<&condition::Set> {
    None
}

fn status_conditions<T: Conditioned>(status: &(dyn Any + Send + Sync)) -> Option<&condition::Set> {
    let status = status.downcast_ref::<T>()?;

    Some(status.conditions())
}
