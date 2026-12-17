//! Canonical dynamic value, schema, definition, registry, and resource model for reconciled.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod columns;
mod conditions;
pub mod definition;
pub mod failure;
pub mod meta;
pub mod name;
pub mod registry;
pub mod schema;
pub mod text;
pub mod value;
