//! Typed Unix-socket client for the reconcile API.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

mod envelope;
pub mod error;
pub mod events;
mod path;
pub mod transport;
