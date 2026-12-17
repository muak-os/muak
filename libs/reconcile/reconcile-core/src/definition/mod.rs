//! Static resource definitions and the registry entries built from them.

mod column;
mod hooks;
mod validation;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::any::{Any, TypeId};

use crate::any::ErasedResource;
use crate::condition;
use crate::key::{ApiVersion, Kind, Name};
use crate::meta::Meta;
use crate::text::{FieldPath, Reason, Text};

/// Identity a resource is validated against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValidationContext {
    /// Name the resource will have.
    pub name: Name,
}

/// Failure returned by a resource validator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError {
    /// Field the failure points at.
    pub field: FieldPath,
    /// Short reason code.
    pub reason: Reason,
}

/// Collection of every validation failure reported in one pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValidationErrors {
    errors: Vec<ValidationError>,
}

/// How many documents of a kind a single source file may declare.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cardinality {
    /// Any number of documents written as an array of tables.
    #[default]
    Many,
    /// At most one document written as a single table.
    Single,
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

/// Column rendered when a resource is printed.
#[derive(Clone, Copy, Debug)]
pub struct PrintColumn {
    /// Column header name.
    pub name: &'static str,
    /// Extracts the column value from the resource spec and status.
    pub value: fn(&(dyn Any + Send + Sync), &(dyn Any + Send + Sync)) -> ColumnValue,
}

/// Static description of a resource kind.
#[derive(Clone, Copy, Debug)]
pub struct Definition {
    api_version: ApiVersion,
    kind: Kind,
    plural: &'static str,
    singular: &'static str,
    short_names: &'static [&'static str],
    print_columns: &'static [PrintColumn],
    status: bool,
    deprecated: bool,
    cardinality: Cardinality,
    spec_type: TypeId,
    status_type: TypeId,
    make: fn(Meta, &(dyn Any + Send + Sync)) -> Option<Box<dyn ErasedResource>>,
    spec_changed: fn(&dyn ErasedResource, &(dyn Any + Send + Sync)) -> Option<bool>,
    status_changed: fn(&dyn ErasedResource, &(dyn Any + Send + Sync)) -> Option<bool>,
    set_spec: fn(&mut dyn ErasedResource, &(dyn Any + Send + Sync)) -> Option<()>,
    set_status: fn(&mut dyn ErasedResource, &(dyn Any + Send + Sync)) -> Option<()>,
    validate: fn(&(dyn Any + Send + Sync), &ValidationContext) -> Result<(), ValidationErrors>,
    conditions: fn(&(dyn Any + Send + Sync)) -> Option<&condition::Set>,
}
