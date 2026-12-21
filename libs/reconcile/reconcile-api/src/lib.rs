//! Wire encoding and dynamic resource API service for reconciled.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod api;
mod apply;
pub mod error;
mod error_details;
pub mod events;
mod parse;
mod read;
pub mod types;
mod wire;
mod write;
