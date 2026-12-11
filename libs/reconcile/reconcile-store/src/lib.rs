//! Resource store contract: type-erased documents, views, watches, and the store trait.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod document;
pub mod errors;
pub mod events;
pub mod in_memory;
pub mod shared;
pub mod store;
pub mod updates;
pub mod views;
