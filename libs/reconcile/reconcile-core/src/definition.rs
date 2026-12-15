//! Static resource definitions and the registry entries built from them.

use alloc::boxed::Box;
use core::any::{Any, TypeId};

use crate::any::ErasedResource;
use crate::key::{ApiVersion, Kind, Name, Namespace};
use crate::meta::Meta;
use crate::text::{FieldPath, Reason, Text};

/// Identity a resource is validated against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValidationContext {
    /// Namespace the resource will live in.
    pub namespace: Namespace,
    /// Name the resource will have.
    pub name: Name,
}

impl ValidationContext {
    /// Builds a validation context from its parts.
    #[must_use = "the context must be passed to validation"]
    pub const fn new(namespace: Namespace, name: Name) -> Self {
        Self { namespace, name }
    }
}

/// Failure returned by a resource validator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError {
    /// Field the failure points at.
    pub field: FieldPath,
    /// Short reason code.
    pub reason: Reason,
}

impl ValidationError {
    /// Builds a validation error from its parts.
    #[must_use = "the error must be returned to the caller"]
    pub const fn new(field: FieldPath, reason: Reason) -> Self {
        Self { field, reason }
    }
}

impl core::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

/// Value rendered in a print column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnValue {
    /// Boolean value.
    Bool(bool),
    /// Unsigned numeric value.
    Number(u64),
    /// Text value, static or owned.
    Text(Text),
}

impl core::fmt::Display for ColumnValue {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            Self::Bool(value) => write!(f, "{value}"),
            Self::Number(value) => write!(f, "{value}"),
            Self::Text(ref value) => write!(f, "{value}"),
        }
    }
}

/// Column rendered when a resource is printed.
#[derive(Clone, Copy, Debug)]
pub struct PrintColumn {
    /// Column header name.
    pub name: &'static str,
    /// Extracts the column value from a resource.
    pub value: fn(&dyn Any) -> ColumnValue,
}

impl PrintColumn {
    /// Builds a print column from its parts.
    #[must_use = "the column must be stored in a definition"]
    pub const fn new(name: &'static str, value: fn(&dyn Any) -> ColumnValue) -> Self {
        Self { name, value }
    }
}

/// Static description of a resource kind.
#[derive(Clone, Copy, Debug)]
pub struct Definition {
    /// API version the kind is registered under.
    pub api_version: ApiVersion,
    /// Kind name.
    pub kind: Kind,
    /// Plural name used in documents and CLI paths.
    pub plural: &'static str,
    /// Singular name used in documents and CLI paths.
    pub singular: &'static str,
    /// Additional short names accepted by the CLI.
    pub short_names: &'static [&'static str],
    /// Type identifier of the concrete spec.
    pub spec_type: TypeId,
    /// Type identifier of the concrete status.
    pub status_type: TypeId,
    /// Builds a new resource from metadata and a type-erased spec.
    pub make: fn(Meta, &(dyn Any + Send + Sync)) -> Option<Box<dyn ErasedResource>>,
    /// Reports whether the spec differs from the stored one.
    pub spec_changed: fn(&dyn ErasedResource, &(dyn Any + Send + Sync)) -> Option<bool>,
    /// Replaces the spec in place.
    pub set_spec: fn(&mut dyn ErasedResource, &(dyn Any + Send + Sync)) -> Option<()>,
    /// Replaces the status in place.
    pub set_status: fn(&mut dyn ErasedResource, &(dyn Any + Send + Sync)) -> Option<()>,
    /// Validator run against the concrete spec.
    pub validate: fn(&(dyn Any + Send + Sync), &ValidationContext) -> Result<(), ValidationError>,
    /// Columns rendered by the CLI.
    pub print_columns: &'static [PrintColumn],
    /// Whether the kind exposes a status subresource.
    pub status: bool,
    /// Whether the kind is deprecated.
    pub deprecated: bool,
}
