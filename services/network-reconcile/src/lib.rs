//! Network reconciliation library for Link model, policy, backend, and service adapters.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod app;
pub mod backend;
pub mod handler;
pub mod registry;
