//! No std, safe resource model: keys, metadata, conditions, specs and definitions.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

#[macro_use]
mod newtype;

pub mod any;
pub mod bounded;
pub mod condition;
pub mod definition;
pub mod finalizer;
pub mod key;
pub mod meta;
pub mod owner;
pub mod registry;
pub mod resource;
pub mod spec;
pub mod text;
